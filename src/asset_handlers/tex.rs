// SPDX-License-Identifier: GPL-3.0-or-later

struct PlaneData {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

pub struct TexHandler {
    texture: Option<PlaneData>,
    pub plane_header: Option<super::assets_common::PlaneHeader>,
    plane: Option<(usize, usize)>,
    palette: Option<(usize, usize)>,
    texture_handle: Option<(u16, bool, egui::TextureHandle)>,
    export_data: Option<Vec<u8>>,
    export_dialog: egui_file_dialog::FileDialog,
    scale: f32,
    rotation: u16,
    flip_horizontal: bool,
}

impl TexHandler {
    pub fn new(
        buffer: &[u8],
        plane: Option<(usize, usize)>,
        palette: Option<(usize, usize)>,
    ) -> Self {
        Self::new_inner(buffer, plane, palette, false)
    }

    pub(crate) fn new_raw(buffer: &[u8], plane: Option<(usize, usize)>) -> Self {
        Self::new_inner(buffer, plane, None, true)
    }

    fn new_inner(
        buffer: &[u8],
        plane: Option<(usize, usize)>,
        palette: Option<(usize, usize)>,
        raw_pixels: bool,
    ) -> Self {
        let plane_data = plane
            .and_then(|(offset, length)| {
                let end = offset.checked_add(length)?;
                buffer.get(offset..end)
            })
            .unwrap_or_default();
        let palette_data = palette
            .and_then(|(offset, length)| {
                let end = offset.checked_add(length)?;
                buffer.get(offset..end)
            })
            .unwrap_or_default();
        let plane_header = super::assets_common::parse_plane_header(plane_data);
        let texture = plane_header.and_then(|header| {
            Self::decode_indexed_plane(plane_data, palette_data, header, raw_pixels)
        });
        let export_dialog = egui_file_dialog::FileDialog::new()
            .allow_path_edit_to_save_file_without_extension(true)
            .as_modal(true)
            .default_pos(egui::Pos2::new(10.0, 10.0))
            .title("Export as Targa Image (*.tga)")
            .allow_file_overwrite(true)
            .default_file_name("Untitled.tga");

        Self {
            texture,
            plane_header,
            plane,
            palette,
            texture_handle: None,
            export_data: None,
            export_dialog,
            scale: 1.0,
            rotation: 0,
            flip_horizontal: false,
        }
    }

    fn decode_indexed_plane(
        plane: &[u8],
        palette_data: &[u8],
        header: super::assets_common::PlaneHeader,
        raw_pixels: bool,
    ) -> Option<PlaneData> {
        if header.magic != 1
            || header.width == 0
            || header.height == 0
            || header.width > 16384
            || header.height > 16384
        {
            return None;
        }
        if header.colour_count == 0 || header.colour_count > 256 {
            return None;
        }

        let palette = if raw_pixels {
            None
        } else {
            let palette = Self::decode_palette(palette_data)?;
            if header.colour_count as usize > palette.len() {
                return None;
            }
            Some(palette)
        };

        let pixel_count = (header.width as usize) * (header.height as usize);

        let four_bpp = header.colour_count <= 16;
        let packed_size = if four_bpp {
            pixel_count.div_ceil(2)
        } else {
            pixel_count
        };
        let expected_size = super::assets_common::PLANE_HEADER_SIZE + packed_size;
        if plane.len() != expected_size {
            return None;
        }
        let pixels = &plane[super::assets_common::PLANE_HEADER_SIZE..expected_size];
        let rgba_size = pixel_count * 4;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(rgba_size.into()).ok()?;

        for pixel_index in 0..pixel_count {
            let palette_index = if four_bpp {
                let packed = pixels[pixel_index / 2];
                if pixel_index.is_multiple_of(2) {
                    (packed & 0x0F) as usize
                } else {
                    (packed >> 4) as usize
                }
            } else {
                pixels[pixel_index] as usize
            };

            if palette_index >= header.colour_count.into() {
                return None;
            }
            if raw_pixels {
                let gray = if four_bpp {
                    (palette_index * 255 / 15) as u8
                } else {
                    palette_index as u8
                };
                rgba.extend_from_slice(&[gray, gray, gray, 255]);
            } else if let Some(palette) = &palette {
                rgba.extend_from_slice(&palette[palette_index]);
            }
        }

        Some(PlaneData {
            width: header.width.into(),
            height: header.height.into(),
            rgba,
        })
    }

    pub(crate) fn decoded_color_image(&self) -> Option<egui::ColorImage> {
        let texture = self.texture.as_ref()?;
        let pixels = texture
            .rgba
            .chunks_exact(4)
            .map(|pixel| {
                egui::Color32::from_rgba_unmultiplied(pixel[0], pixel[1], pixel[2], pixel[3])
            })
            .collect();
        Some(egui::ColorImage::new(
            [texture.width, texture.height],
            pixels,
        ))
    }

    fn decode_palette(data: &[u8]) -> Option<Vec<[u8; 4]>> {
        for (relative, magic) in data.windows(2).enumerate() {
            if magic != [1, 0] {
                continue;
            }

            let header = &data[relative..];
            if header.len() < 4 {
                continue;
            }

            let count_and_flag = u16::from_le_bytes([header[2], header[3]]);
            let count = (count_and_flag & 0x7FFF) as usize;
            let colors_end = 4 + count * 3;
            if count == 0 || colors_end > header.len() {
                continue;
            }

            let mut palette: Vec<[u8; 4]> = header[4..colors_end]
                .chunks_exact(3)
                .map(|rgb| {
                    [
                        (rgb[0] << 2) | (rgb[0] >> 4),
                        (rgb[1] << 2) | (rgb[1] >> 4),
                        (rgb[2] << 2) | (rgb[2] >> 4),
                        255,
                    ]
                })
                .collect();
            if count_and_flag & 0x8000 != 0 {
                palette[0][3] = 0;
            }
            return Some(palette);
        }
        None
    }

    fn encode_tga(
        texture: &PlaneData,
        rotation: u16,
        flip_horizontal: bool,
    ) -> Result<Vec<u8>, &'static str> {
        if texture.width == 0
            || texture.height == 0
            || texture.width > u16::MAX as usize
            || texture.height > u16::MAX as usize
        {
            return Err("Texture dimensions are not supported by the TGA format.");
        }

        let pixel_data_size = texture
            .width
            .checked_mul(texture.height)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or("Texture data size overflowed.")?;
        if texture.rgba.len() != pixel_data_size {
            return Err("Texture pixel data does not match its dimensions.");
        }

        let rotation = rotation % 4;
        let (width, height) = Self::rotated_dimensions(texture.width, texture.height, rotation);
        let tga_size = 18usize
            .checked_add(pixel_data_size)
            .ok_or("Texture data size overflowed.")?;
        let mut tga = Vec::new();
        tga.try_reserve_exact(tga_size)
            .map_err(|_| "Unable to allocate TGA data.")?;
        tga.extend_from_slice(&[0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        tga.extend_from_slice(&(width as u16).to_le_bytes());
        tga.extend_from_slice(&(height as u16).to_le_bytes());
        tga.extend_from_slice(&[32, 0x28]);
        tga.resize(tga_size, 0);

        for y in 0..texture.height {
            for x in 0..texture.width {
                let (rotated_x, rotated_y) = Self::transformed_position(
                    x,
                    y,
                    texture.width,
                    texture.height,
                    rotation,
                    flip_horizontal,
                );
                let source = (y * texture.width + x) * 4;
                let destination = 18 + (rotated_y * width + rotated_x) * 4;
                tga[destination..destination + 4].copy_from_slice(&[
                    texture.rgba[source + 2],
                    texture.rgba[source + 1],
                    texture.rgba[source],
                    texture.rgba[source + 3],
                ]);
            }
        }

        Ok(tga)
    }

    fn rotated_dimensions(width: usize, height: usize, rotation: u16) -> (usize, usize) {
        if rotation % 2 == 0 {
            (width, height)
        } else {
            (height, width)
        }
    }

    fn transformed_position(
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        rotation: u16,
        flip_horizontal: bool,
    ) -> (usize, usize) {
        let (rotated_width, _) = Self::rotated_dimensions(width, height, rotation);
        let (mut rotated_x, rotated_y) = match rotation % 4 {
            1 => (height - 1 - y, x),
            2 => (width - 1 - x, height - 1 - y),
            3 => (y, width - 1 - x),
            _ => (x, y),
        };
        if flip_horizontal {
            rotated_x = rotated_width - 1 - rotated_x;
        }
        (rotated_x, rotated_y)
    }

    fn export_texture_as_tga(&mut self) {
        let Some(texture) = &self.texture else {
            eprintln!("No decoded texture is available to export.");
            return;
        };

        match Self::encode_tga(texture, self.rotation, self.flip_horizontal) {
            Ok(data) => {
                self.export_data = Some(data);
                self.export_dialog.save_file();
            }
            Err(error) => eprintln!("Failed to encode TGA: {}", error),
        }
    }

    fn set_transform(
        texture: &PlaneData,
        rotation: u16,
        flip_horizontal: bool,
    ) -> Option<egui::ColorImage> {
        let rotation = rotation % 4;
        let (rotated_width, rotated_height) =
            Self::rotated_dimensions(texture.width, texture.height, rotation);
        let pixel_count = rotated_width.checked_mul(rotated_height)?;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(pixel_count).ok()?;
        pixels.resize(pixel_count, egui::Color32::TRANSPARENT);

        for y in 0..texture.height {
            for x in 0..texture.width {
                let (rotated_x, rotated_y) = Self::transformed_position(
                    x,
                    y,
                    texture.width,
                    texture.height,
                    rotation,
                    flip_horizontal,
                );
                let source = (y * texture.width + x) * 4;
                let destination = rotated_y * rotated_width + rotated_x;
                pixels[destination] = egui::Color32::from_rgba_unmultiplied(
                    texture.rgba[source],
                    texture.rgba[source + 1],
                    texture.rgba[source + 2],
                    texture.rgba[source + 3],
                );
            }
        }

        Some(egui::ColorImage::new(
            [rotated_width, rotated_height],
            pixels,
        ))
    }

    pub(crate) fn display_texture(&mut self, ui: &mut egui::Ui) {
        let Some(texture) = &self.texture else {
            ui.label("No texture could be decoded.");
            return;
        };

        if self
            .texture_handle
            .as_ref()
            .map_or(true, |(rotation, flip_horizontal, _)| {
                *rotation != self.rotation || *flip_horizontal != self.flip_horizontal
            })
        {
            let Some(image) = Self::set_transform(texture, self.rotation, self.flip_horizontal)
            else {
                ui.label("Unable to process texture.");
                return;
            };
            let cache_key = format!(
                "tex_cached_{}_{}_transform_{}_{}",
                self.plane.map_or(usize::MAX, |(offset, _)| offset),
                self.palette.map_or(usize::MAX, |(offset, _)| offset),
                self.rotation,
                self.flip_horizontal
            );
            self.texture_handle = Some((
                self.rotation,
                self.flip_horizontal,
                ui.ctx()
                    .load_texture(cache_key, image, egui::TextureOptions::NEAREST),
            ));
        }

        let Some((_, _, handle)) = self.texture_handle.as_ref() else {
            ui.label("Unable to set texture handle.");
            return;
        };

        egui::Frame::new()
            .fill(egui::Color32::BLACK)
            .stroke(egui::Stroke::new(1.0, ui.visuals().code_bg_color))
            .show(ui, |ui| {
                ui.add(
                    egui::Image::new(handle)
                        .maintain_aspect_ratio(true)
                        .fit_to_exact_size(handle.size_vec2() * self.scale),
                );
            });

        ui.add_space(5.0);
        ui.horizontal(|ui| {
            ui.label("Scale:");
            ui.add(
                egui::Slider::new(&mut self.scale, 0.25..=8.0)
                    .logarithmic(true)
                    .fixed_decimals(1)
                    .update_while_editing(false),
            );
            ui.separator();
            ui.label("Rotate:");
            if ui.button("-90°").clicked() {
                self.rotation = (self.rotation + 3) % 4;
            }
            ui.label(format!("{}°", self.rotation * 90));
            if ui.button("+90°").clicked() {
                self.rotation = (self.rotation + 1) % 4;
            }
            ui.separator();
            if ui
                .selectable_label(self.flip_horizontal, "Flip H")
                .clicked()
            {
                self.flip_horizontal = !self.flip_horizontal;
            }
            ui.separator();
            if ui
                .add_sized([80.0, 20.0], egui::Button::new("Export as .tga"))
                .on_hover_text("Exports the texture as a Targa image (.tga).")
                .clicked()
            {
                self.export_texture_as_tga();
            };
        });
    }
}

impl super::assets_common::AssetHandler for TexHandler {
    fn update(&mut self, ctx: &egui::Context) -> bool {
        self.export_dialog.update(ctx);
        if let Some(path) = self.export_dialog.take_picked() {
            match self.export_data.take() {
                Some(data) => match std::fs::File::create(&path) {
                    Ok(mut output) => {
                        if let Err(error) = std::io::Write::write_all(&mut output, &data) {
                            eprintln!("Failed to write {:?}: {}", path, error);
                        }
                    }

                    Err(error) => {
                        eprintln!("Failed to create {:?}: {}", path, error);
                    }
                },
                None => eprintln!("No prepared TGA data is available to export."),
            }
        }
        false
    }

    fn display_right_panel(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.heading("TEX Asset");
        ui.label("TEX assets contain references to BMP (texture plane/pixel data) and PAL (colour palette) data, so that they can be matched together.\n\nOwl reads the pixel and palette data for previewing purposes, but the TEX asset itself does not contain that data.");
    }

    fn display_centre_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(5.0);
        ui.horizontal(|ui| {
            egui::Grid::new("tex_data_grid")
                .num_columns(2)
                .striped(true)
                .min_col_width(150.0)
                .show(ui, |ui| {
                    if let Some(header) = self.plane_header {
                        ui.strong("TEX Asset Data");
                        ui.end_row();
                        ui.label("Width");
                        ui.label(format!("{}", header.width));
                        ui.end_row();

                        ui.label("Height");
                        ui.label(format!("{}", header.height));
                        ui.end_row();

                        ui.label("Number of Colours");
                        ui.label(format!("{}", header.colour_count));
                        ui.end_row();

                        ui.label("Bits Per Pixel:");
                        match header.colour_count {
                            1..=16 => ui.label("4"),
                            17..=256 => ui.label("8"),
                            _ => ui.label("Unsupported bit depth"),
                        };
                        ui.end_row();

                        ui.label("Plane Data");
                        if let Some((offset, length)) = self.plane {
                            ui.label(format!("{} bytes at {:#02X}", length, offset));
                        } else {
                            ui.label("Plane data not resolved");
                        }
                        ui.end_row();

                        ui.label("Palette Data");
                        if let Some((offset, length)) = self.palette {
                            ui.label(format!("{} bytes at {:#02X}", length, offset));
                        } else {
                            ui.label("Palette data not resolved");
                        }
                        ui.end_row();

                        ui.label("Unknown Header Values");
                        ui.label(format!(
                            "{:#02X}, {:#02X}",
                            header.unknown_08, header.unknown_0a
                        ));
                        ui.end_row();
                    } else {
                        ui.label("The plane header is missing or in an unexpected format.");
                    }
                });
        });
        ui.separator();
        ui.add_space(5.0);
        self.display_texture(ui);
    }
}
