// SPDX-License-Identifier: GPL-3.0-or-later

const EXTRA_HEADER_SIZE: usize = 24;
const REFERENCE_ENTRY_SIZE: usize = 8;

struct AtxFrame {
    asset_index: usize,
    image: egui::ColorImage,
    repeat_count: usize,
}

struct AtxSequence {
    dimensions: [usize; 2],
    frames: Vec<AtxFrame>,
}

pub struct AtxHandler {
    sequences: Vec<AtxSequence>,
    current_sequence: usize,
    current_frame: usize,
    playing: bool,
    frames_per_second: u32,
    last_frame_time: std::time::Instant,
    texture_handle: Option<(usize, usize, u16, bool, egui::TextureHandle)>,
    export_data: Option<Vec<u8>>,
    export_dialog: egui_file_dialog::FileDialog,
    scale: f32,
    rotation: u16,
    flip_horizontal: bool,
    drop_duplicate_frames: bool,
}

impl AtxHandler {
    pub(crate) fn referenced_asset_indices(extra_data: &[u8], asset_count: usize) -> Vec<usize> {
        let Some(offset_bytes) = extra_data.get(..4) else {
            return Vec::new();
        };
        let reference_table_offset = u32::from_le_bytes(offset_bytes.try_into().unwrap()) as usize;
        if reference_table_offset < EXTRA_HEADER_SIZE {
            return Vec::new();
        }

        extra_data
            .get(reference_table_offset..)
            .unwrap_or_default()
            .chunks_exact(REFERENCE_ENTRY_SIZE)
            .filter_map(|entry| {
                let index = u32::from_le_bytes(entry[..4].try_into().ok()?) as usize;
                let reserved = u32::from_le_bytes(entry[4..].try_into().ok()?);
                (reserved == 0 && index < asset_count).then_some(index)
            })
            .collect()
    }

    pub(crate) fn new(frames: Vec<(usize, egui::ColorImage)>) -> Self {
        let mut sequences: Vec<AtxSequence> = Vec::new();
        let mut sequence_indices = std::collections::HashMap::new();
        let mut previous_asset_index = None;
        let mut previous_frame_location: Option<(usize, usize)> = None;
        for (asset_index, image) in frames {
            if previous_asset_index == Some(asset_index) {
                if let Some((sequence_index, frame_index)) = previous_frame_location {
                    sequences[sequence_index].frames[frame_index].repeat_count += 1;
                }
                continue;
            }
            previous_asset_index = Some(asset_index);

            let dimensions = image.size;
            let sequence_index = *sequence_indices.entry(dimensions).or_insert_with(|| {
                sequences.push(AtxSequence {
                    dimensions,
                    frames: Vec::new(),
                });
                sequences.len() - 1
            });
            sequences[sequence_index].frames.push(AtxFrame {
                asset_index,
                image,
                repeat_count: 1,
            });
            previous_frame_location =
                Some((sequence_index, sequences[sequence_index].frames.len() - 1));
        }

        Self {
            sequences,
            current_sequence: 0,
            current_frame: 0,
            playing: true,
            frames_per_second: 8,
            last_frame_time: std::time::Instant::now(),
            texture_handle: None,
            export_data: None,
            export_dialog: egui_file_dialog::FileDialog::new()
                .allow_path_edit_to_save_file_without_extension(true)
                .as_modal(true)
                .default_pos(egui::Pos2::new(10.0, 10.0))
                .title("Export as Animated GIF (*.gif)")
                .allow_file_overwrite(true)
                .default_file_name("Untitled.gif"),
            scale: 1.0,
            rotation: 0,
            flip_horizontal: false,
            drop_duplicate_frames: false,
        }
    }

    fn sequence_frame_count(sequence: &AtxSequence, drop_duplicates: bool) -> usize {
        sequence
            .frames
            .iter()
            .map(|frame| {
                if drop_duplicates {
                    1
                } else {
                    frame.repeat_count
                }
            })
            .sum()
    }

    fn frame_at(
        sequence: &AtxSequence,
        mut frame_index: usize,
        drop_duplicates: bool,
    ) -> Option<(usize, &AtxFrame)> {
        for (index, frame) in sequence.frames.iter().enumerate() {
            let repeat_count = if drop_duplicates {
                1
            } else {
                frame.repeat_count
            };
            if frame_index < repeat_count {
                return Some((index, frame));
            }
            frame_index -= repeat_count;
        }
        None
    }

    fn transform_image(
        image: &egui::ColorImage,
        rotation: u16,
        flip_horizontal: bool,
    ) -> Option<egui::ColorImage> {
        let rotation = rotation % 4;
        let (width, height) = (image.size[0], image.size[1]);
        let (rotated_width, rotated_height) = if rotation % 2 == 0 {
            (width, height)
        } else {
            (height, width)
        };
        let pixel_count = rotated_width.checked_mul(rotated_height)?;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(pixel_count).ok()?;
        pixels.resize(pixel_count, egui::Color32::TRANSPARENT);

        for y in 0..height {
            for x in 0..width {
                let (mut rotated_x, rotated_y) = match rotation {
                    1 => (height - 1 - y, x),
                    2 => (width - 1 - x, height - 1 - y),
                    3 => (y, width - 1 - x),
                    _ => (x, y),
                };
                if flip_horizontal {
                    rotated_x = rotated_width - 1 - rotated_x;
                }
                pixels[rotated_y * rotated_width + rotated_x] = image.pixels[y * width + x];
            }
        }

        Some(egui::ColorImage::new(
            [rotated_width, rotated_height],
            pixels,
        ))
    }

    fn encode_gif(
        frames: &[AtxFrame],
        frames_per_second: u32,
        rotation: u16,
        flip_horizontal: bool,
        drop_duplicates: bool,
    ) -> Result<Vec<u8>, String> {
        if frames.is_empty() || frames_per_second == 0 {
            return Err(
                "The selected ATX sequence has no frames or an invalid playback rate.".into(),
            );
        }

        let mut output = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut output);
            encoder
                .set_repeat(image::codecs::gif::Repeat::Infinite)
                .map_err(|error| error.to_string())?;
            let delay = image::Delay::from_numer_denom_ms(1000, frames_per_second);

            for frame in frames {
                let transformed = Self::transform_image(&frame.image, rotation, flip_horizontal)
                    .ok_or_else(|| {
                        "Unable to transform an ATX frame for GIF export.".to_string()
                    })?;
                let width =
                    u32::try_from(transformed.size[0]).map_err(|error| error.to_string())?;
                let height =
                    u32::try_from(transformed.size[1]).map_err(|error| error.to_string())?;
                let rgba = transformed
                    .pixels
                    .iter()
                    .flat_map(|pixel| pixel.to_srgba_unmultiplied())
                    .collect();
                let rgba_image = image::RgbaImage::from_raw(width, height, rgba)
                    .ok_or_else(|| "Unable to prepare an ATX frame for GIF export.".to_string())?;
                let repeat_count = if drop_duplicates {
                    1
                } else {
                    frame.repeat_count
                };
                for _ in 1..repeat_count {
                    encoder
                        .encode_frame(image::Frame::from_parts(rgba_image.clone(), 0, 0, delay))
                        .map_err(|error| error.to_string())?;
                }
                encoder
                    .encode_frame(image::Frame::from_parts(rgba_image, 0, 0, delay))
                    .map_err(|error| error.to_string())?;
            }
        }
        Ok(output)
    }

    fn export_as_gif(&mut self) {
        let Some(sequence) = self.sequences.get(self.current_sequence) else {
            eprintln!("No ATX sequence is available to export.");
            return;
        };
        match Self::encode_gif(
            &sequence.frames,
            self.frames_per_second,
            self.rotation,
            self.flip_horizontal,
            self.drop_duplicate_frames,
        ) {
            Ok(data) => {
                self.export_data = Some(data);
                self.export_dialog.save_file();
            }
            Err(error) => eprintln!("Failed to encode GIF: {}", error),
        }
    }
}

impl super::assets_common::AssetHandler for AtxHandler {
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

                    Err(error) => eprintln!("Failed to create {:?}: {}", path, error),
                },
                None => eprintln!("No prepared GIF data is available to export."),
            }
        }

        let frame_count = self
            .sequences
            .get(self.current_sequence)
            .map_or(0, |sequence| {
                Self::sequence_frame_count(sequence, self.drop_duplicate_frames)
            });
        if self.playing && frame_count > 1 {
            let interval = std::time::Duration::from_secs_f32(1.0 / self.frames_per_second as f32);
            let now = std::time::Instant::now();
            if now.duration_since(self.last_frame_time) >= interval {
                self.current_frame = (self.current_frame + 1) % frame_count;
                self.last_frame_time = now;
            }
            ctx.request_repaint_after(interval);
        }
        false
    }

    fn display_right_panel(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.heading("ATX Asset");
        ui.label("ATX contains sequences of asset references. Some are used for animated textures, and possibly other purposes also.\n\nOwl previews referenced TEX assets in order.");
    }

    fn display_centre_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(5.0);
        if self.sequences.is_empty() {
            ui.label("No referenced TEX assets could be previewed.");
            return;
        }

        if self.sequences.len() > 1 {
            let labels: Vec<String> = self
                .sequences
                .iter()
                .map(|sequence| {
                    format!(
                        "{} × {} ({} frames)",
                        sequence.dimensions[0],
                        sequence.dimensions[1],
                        Self::sequence_frame_count(sequence, self.drop_duplicate_frames)
                    )
                })
                .collect();
            let mut selected_sequence = self.current_sequence;

            ui.horizontal(|ui| {
                ui.label("Sequence:");
                egui::ComboBox::from_id_salt("atx_dimension_group")
                    .selected_text(&labels[self.current_sequence])
                    .show_ui(ui, |ui| {
                        for (index, label) in labels.iter().enumerate() {
                            ui.selectable_value(&mut selected_sequence, index, label);
                        }
                    });
            });
            ui.add_space(2.0);
            if selected_sequence != self.current_sequence {
                self.current_sequence = selected_sequence;
                self.current_frame = 0;
                self.last_frame_time = std::time::Instant::now();
            }
        }

        let sequence = &self.sequences[self.current_sequence];
        let frame_count = Self::sequence_frame_count(sequence, self.drop_duplicate_frames);
        let Some((source_frame_index, frame)) =
            Self::frame_at(sequence, self.current_frame, self.drop_duplicate_frames)
        else {
            ui.label("No frames are available in this sequence.");
            return;
        };

        if self.texture_handle.as_ref().map_or(
            true,
            |(sequence_index, frame_index, rotation, flip_horizontal, _)| {
                *sequence_index != self.current_sequence
                    || *frame_index != source_frame_index
                    || *rotation != self.rotation
                    || *flip_horizontal != self.flip_horizontal
            },
        ) {
            self.texture_handle = None;
            if let Some(image) =
                Self::transform_image(&frame.image, self.rotation, self.flip_horizontal)
            {
                let handle = ui.ctx().load_texture(
                    format!(
                        "atx_frame_{}_{}_{}_transform_{}_{}",
                        self.current_sequence,
                        frame.asset_index,
                        source_frame_index,
                        self.rotation,
                        self.flip_horizontal
                    ),
                    image,
                    egui::TextureOptions::NEAREST,
                );
                self.texture_handle = Some((
                    self.current_sequence,
                    source_frame_index,
                    self.rotation,
                    self.flip_horizontal,
                    handle,
                ));
            } else {
                ui.label("Unable to process texture.");
            }
        }

        if let Some((_, _, _, _, handle)) = &self.texture_handle {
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
        }

        ui.add_space(5.0);
        ui.label(format!(
            "Frame {} of {}",
            self.current_frame + 1,
            frame_count,
        ));
        ui.horizontal(|ui| {
            if ui
                .button(if self.playing { "Pause" } else { "Play" })
                .clicked()
            {
                self.playing = !self.playing;
                self.last_frame_time = std::time::Instant::now();
                ui.ctx().request_repaint();
            }
            if ui.button("Previous").clicked() {
                self.current_frame = (self.current_frame + frame_count - 1) % frame_count;
                self.last_frame_time = std::time::Instant::now();
            }
            if ui.button("Next").clicked() {
                self.current_frame = (self.current_frame + 1) % frame_count;
                self.last_frame_time = std::time::Instant::now();
            }
        });
        ui.add_space(3.0);
        ui.horizontal(|ui| {
            ui.label("Speed:");
            ui.add(egui::Slider::new(&mut self.frames_per_second, 1..=30).suffix(" FPS"));
        });

        ui.add_space(3.0);
        let export_gif = ui
            .horizontal(|ui| {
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
                    .selectable_label(self.drop_duplicate_frames, "Drop duplicate frames")
                    .on_hover_text("Drop consecutive references to the same frame.")
                    .clicked()
                {
                    self.drop_duplicate_frames = !self.drop_duplicate_frames;
                    self.current_frame = 0;
                    self.last_frame_time = std::time::Instant::now();
                }
                ui.separator();
                ui.add_sized([100.0, 20.0], egui::Button::new("Export as .gif"))
                    .on_hover_text("Exports a looping GIF animation (.gif).")
                    .clicked()
            })
            .inner;
        if export_gif {
            self.export_as_gif();
        }
    }
}
