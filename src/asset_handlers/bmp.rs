// SPDX-License-Identifier: GPL-3.0-or-later

pub struct BmpHandler {
    texture_handler: super::tex::TexHandler,
}

impl BmpHandler {
    pub fn new(buffer: &[u8], asset_data: (usize, usize)) -> Self {
        Self {
            texture_handler: super::tex::TexHandler::new_raw(buffer, Some(asset_data)),
        }
    }
}

impl super::assets_common::AssetHandler for BmpHandler {
    fn update(&mut self, ctx: &egui::Context) -> bool {
        self.texture_handler.update(ctx)
    }

    fn display_right_panel(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.label("BMP Assets are a texture plane/contain raw pixel data.\n\nOwl displays a grayscale preview to represent this; locate the TEX asset that links to this BMP asset to view it with the palette applied.");
    }

    fn display_centre_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(5.0);
        ui.horizontal(|ui| {
            egui::Grid::new("bmp_data_grid")
                .num_columns(2)
                .striped(true)
                .min_col_width(150.0)
                .show(ui, |ui| {
                    if let Some(header) = self.texture_handler.plane_header {
                        ui.strong("BMP Asset Data");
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

                        ui.label("Unknown Header Values");
                        ui.label(format!(
                            "{:#02X}, {:#02X}",
                            header.unknown_08, header.unknown_0a
                        ));
                        ui.end_row();
                    } else {
                        ui.label("The header is missing or in an unexpected format.");
                    }
                });
        });
        ui.separator();
        ui.add_space(5.0);
        self.texture_handler.display_texture(ui);
    }
}
