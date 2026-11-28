// SPDX-License-Identifier: GPL-3.0-or-later

use egui::ColorImage;

#[derive(Clone, Copy)]
struct PaletteEntry {
    offset: usize,
    red: u8,
    green: u8,
    blue: u8,
}

pub struct PALHandler {
    file: std::rc::Rc<std::cell::RefCell<crate::PsyFile>>,
    offset: usize,
    length: usize,
    texture_handle: Option<egui::TextureHandle>,
    palette: Vec<PaletteEntry>,
    data_view_dirty: bool,
}

impl PALHandler {
    pub fn new(
        file: std::rc::Rc<std::cell::RefCell<crate::PsyFile>>,
        offset: usize,
        length: usize,
    ) -> Self {
        let mut handler = Self {
            file,
            offset,
            length,
            texture_handle: None,
            palette: Vec::new(),
            data_view_dirty: false,
        };
        handler.reload_palette();
        handler
    }

    fn reload_palette(&mut self) {
        let file = self.file.borrow();
        let slice = &file.buffer[self.offset.min(file.buffer.len())
            ..self
                .offset
                .saturating_add(self.length)
                .min(file.buffer.len())];
        let mut palette = Vec::new();
        if slice.len() >= 5 {
            // Some files have 01 00 before the real palette header.
            for rel_pos in 0..=slice.len() - 2 {
                if slice[rel_pos] != 1 || slice[rel_pos + 1] != 0 {
                    continue;
                }

                let data = &slice[rel_pos..];
                if data.len() < 5 {
                    continue;
                }

                // Colour count is an 8-bit value, unless it is zero, in which case it's a 16-bit value.
                let size_check = data[2];
                let (num_colours, colours_offset) = if size_check == 0 {
                    (u16::from_le_bytes([data[3], data[4]]) as usize, 0x5)
                } else {
                    (size_check as usize, 0x4)
                };

                let header_offset = self.offset.min(file.buffer.len()) + rel_pos;
                for index in 0..num_colours {
                    let byte_offset = header_offset + colours_offset + index * 3;
                    palette.push(PaletteEntry {
                        offset: byte_offset,
                        red: file.buffer[byte_offset],
                        green: file.buffer[byte_offset + 1],
                        blue: file.buffer[byte_offset + 2],
                    });
                }
                break;
            }
        }

        self.palette = palette;
        self.texture_handle = None;
    }

    fn palette_to_color_image(&self) -> ColorImage {
        if self.palette.is_empty() {
            return crate::asset_handlers::assets_common::create_checkerboard_texture(32, 32, 6);
        }

        let swatch_size = 0x14;
        let width = self.palette.len() * swatch_size;
        let mut pixels = vec![egui::Color32::BLACK; width * swatch_size];

        for (slot_index, entry) in self.palette.iter().enumerate() {
            let x_start = slot_index * swatch_size;
            let color = egui::Color32::from_rgb(entry.red, entry.green, entry.blue);
            for y in 0..swatch_size {
                let start = y * width + x_start;
                pixels[start..start + swatch_size].fill(color);
            }
        }

        ColorImage::new([width, swatch_size], pixels)
    }

    fn ensure_texture(&mut self, ctx: &egui::Context) -> egui::TextureHandle {
        if let Some(handle) = &self.texture_handle {
            return handle.clone();
        }

        let key = format!("pal_preview_{:X}_{:X}", self.offset, self.length);
        let handle = ctx.load_texture(
            key,
            self.palette_to_color_image(),
            egui::TextureOptions::NEAREST,
        );
        self.texture_handle = Some(handle.clone());
        handle
    }
}

impl super::assets_common::AssetHandler for PALHandler {
    fn update(&mut self, _ctx: &egui::Context) -> bool {
        std::mem::take(&mut self.data_view_dirty)
    }

    fn display_right_panel(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.heading("PAL Asset");
        ui.label("Palette assets define an ordered list of RGB colours. Owl displays the palette as a horizontal strip of swatches and lets each entry be edited in-place.");
    }

    fn display_centre_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(5.0);
        ui.horizontal(|ui| {
            egui::Grid::new("pal_data_grid")
                .num_columns(2)
                .striped(true)
                .min_col_width(150.0)
                .show(ui, |ui| {
                    ui.strong("PAL Asset Data");
                    ui.end_row();

                    ui.label("Number of Colours");
                    ui.label(format!("{}", self.palette.len()));
                    ui.end_row();
                });
        });
        ui.separator();
        ui.add_space(5.0);
        let texture_handle = self.ensure_texture(ui.ctx());

        ui.add_space(5.0);
        let max_width = ui.available_width().min(texture_handle.size_vec2().x);
        let size = egui::vec2(max_width.max(32.0), texture_handle.size_vec2().y);
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(ui.available_width());
            ui.add(
                egui::Image::new(&texture_handle)
                    .maintain_aspect_ratio(false)
                    .fit_to_exact_size(size),
            );
        });
        ui.add_space(10.0);

        egui::ScrollArea::both().show(ui, |ui| {
            ui.set_max_width(ui.available_width());
            let table_id = format!("pal_table_{:X}", self.offset);
            egui::Grid::new(table_id)
                .striped(true)
                .min_col_width(70.0)
                .show(ui, |ui| {
                    ui.strong("Offset");
                    ui.strong("Red");
                    ui.strong("Green");
                    ui.strong("Blue");
                    ui.strong("Colour");
                    ui.end_row();

                    for entry in self.palette.iter_mut() {
                        let mut display_red = entry.red as i32;
                        let mut display_green = entry.green as i32;
                        let mut display_blue = entry.blue as i32;

                        ui.label(format!("{:#X}", entry.offset));

                        let response = ui.add(egui::DragValue::new(&mut display_red).speed(1.0));
                        let mut color_changed = false;
                        if response.changed() {
                            entry.red = display_red.clamp(0, 255) as u8;
                            color_changed = true;
                        }

                        let response = ui.add(egui::DragValue::new(&mut display_green).speed(1.0));
                        if response.changed() {
                            entry.green = display_green.clamp(0, 255) as u8;
                            color_changed = true;
                        }

                        let response = ui.add(egui::DragValue::new(&mut display_blue).speed(1.0));
                        if response.changed() {
                            entry.blue = display_blue.clamp(0, 255) as u8;
                            color_changed = true;
                        }
                        if color_changed {
                            self.file.borrow_mut().buffer[entry.offset..entry.offset + 3]
                                .copy_from_slice(&[entry.red, entry.green, entry.blue]);
                            self.texture_handle = None;
                            self.data_view_dirty = true;
                        }

                        let color = egui::Color32::from_rgb(entry.red, entry.green, entry.blue);
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(32.0, 18.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 2.0, color);
                        ui.painter().rect_stroke(
                            rect,
                            2.0,
                            egui::Stroke::new(
                                1.0,
                                ui.visuals().widgets.noninteractive.fg_stroke.color,
                            ),
                            egui::StrokeKind::Inside,
                        );
                        ui.end_row();
                    }
                });
        });
    }
}
