// SPDX-License-Identifier: GPL-3.0-or-later

use rayon::prelude::*;

pub struct RDTHandler {
    assets: Vec<crate::asset_handlers::assets_common::AssetHeader>,
    asset_changed: bool,
    asset_counts: std::collections::HashMap<crate::asset_handlers::assets_common::AssetType, usize>,
    asset_indices_by_reference: std::collections::HashMap<u32, usize>,
    current_asset_handler: Option<Box<dyn crate::asset_handlers::assets_common::AssetHandler>>,
    export_data: Vec<u8>,
    export_dialog: egui_file_dialog::FileDialog,
    file: std::rc::Rc<std::cell::RefCell<crate::PsyFile>>,
    root_label: String,
    selected_asset: Option<usize>,
    rda_indices: Vec<Vec<u32>>,
    found_asset_types: Vec<crate::asset_handlers::assets_common::AssetType>,
    asset_type_filter: Vec<crate::asset_handlers::assets_common::AssetType>,
    filter_text: String,
}

impl crate::PsyFileHandler for RDTHandler {
    fn update(&mut self, gui: &mut crate::gui_common::CoreGUI, ctx: &egui::Context) {
        self.export_dialog.update(ctx);
        if let Some(path) = self.export_dialog.take_picked() {
            if !self.export_data.is_empty() {
                match std::fs::File::create(&path) {
                    Ok(mut output) => {
                        if let Err(error) =
                            std::io::Write::write_all(&mut output, &self.export_data)
                        {
                            eprintln!("Failed to write {:?}: {}", path, error);
                        }
                    }

                    Err(error) => {
                        eprintln!("Failed to create {:?}: {}", path, error);
                    }
                }
            }
            self.export_data.clear();
        }

        if !self.asset_changed {
            let data_view_dirty = if let Some(asset_handler) = self.current_asset_handler.as_mut() {
                asset_handler.update(ctx)
            } else {
                false
            };

            if data_view_dirty {
                if let Some(mut asset) = self.get_asset_data(true) {
                    gui.update_data_view(&mut asset);
                }
            }
            return;
        }

        self.current_asset_handler = None;
        if self.selected_asset.is_some_and(|id| id < self.assets.len()) {
            if let Some(mut asset) = self.get_asset_data(true) {
                gui.update_data_view(&mut asset);
            } else {
                gui.update_data_view(&mut []);
            }
        } else {
            gui.update_data_view(&mut []);
        }
        self.asset_changed = false;
    }

    fn display_left_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Find:");
            ui.text_edit_singleline(&mut self.filter_text);
        });

        ui.add_space(1.0);

        ui.horizontal(|ui| {
            ui.label("Type:");

            let selected_text = if self.asset_type_filter.is_empty() {
                "ALL".to_owned()
            } else {
                let mut s = String::new();
                for (idx, t) in self.asset_type_filter.iter().enumerate() {
                    if idx > 0 {
                        s.push_str(", ");
                    }
                    s.push(crate::asset_handlers::assets_common::AssetType::get_icon(t));
                    s.push(' ');
                    s.push_str(crate::asset_handlers::assets_common::AssetType::get_name(t));
                }
                s
            };

            egui::ComboBox::from_id_salt("asset_type_filter")
                .wrap_mode(egui::TextWrapMode::Wrap)
                .selected_text(selected_text)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(self.asset_type_filter.is_empty(), "ALL / CLEAR FILTER")
                        .clicked()
                    {
                        self.asset_type_filter.clear();
                    }

                    for &t in &self.found_asset_types {
                        let selected = self.asset_type_filter.contains(&t);

                        let mut label = String::new();
                        label.push(crate::asset_handlers::assets_common::AssetType::get_icon(
                            &t,
                        ));
                        label.push(' ');
                        label.push_str(crate::asset_handlers::assets_common::AssetType::get_name(
                            &t,
                        ));

                        if ui.selectable_label(selected, label).clicked() {
                            if selected {
                                self.asset_type_filter.retain(|x| *x != t);
                            } else {
                                self.asset_type_filter.push(t);
                            }
                        }
                    }
                });
        });

        let filter_text = self.filter_text.to_lowercase();
        let do_text_filter = !filter_text.is_empty();
        let type_filter = &self.asset_type_filter;

        let filtered_indices: Vec<usize> = self
            .assets
            .iter()
            .enumerate()
            .filter_map(|(i, asset)| {
                if !type_filter.is_empty() && !type_filter.contains(&asset.asset_type) {
                    return None;
                }

                if do_text_filter {
                    let name_lower = asset.asset_name.to_lowercase();
                    if !name_lower.contains(&filter_text) {
                        return None;
                    }
                }

                Some(i)
            })
            .collect();

        ui.add_space(2.0);

        let row_height = ui
            .text_style_height(&egui::TextStyle::Body)
            .max(ui.spacing().interact_size.y);
        let clicked_index = egui::ScrollArea::vertical()
            .id_salt("rdt_left_panel")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .show_rows(ui, row_height, filtered_indices.len(), |ui, row_range| {
                let mut current_selection = self.selected_asset.unwrap_or(self.assets.len());
                let mut clicked_index = None;

                for row in row_range {
                    let asset_index = filtered_indices[row];
                    let asset = &self.assets[asset_index];
                    ui.set_min_width(ui.available_width());
                    let response = if do_text_filter {
                        let display_name = Self::highlight_text(&asset.asset_name, &filter_text);
                        ui.selectable_value(&mut current_selection, asset_index, display_name)
                    } else {
                        ui.selectable_value(
                            &mut current_selection,
                            asset_index,
                            asset.asset_name.as_str(),
                        )
                    };
                    if response.clicked() {
                        clicked_index = Some(asset_index);
                    }
                }

                clicked_index
            })
            .inner;

        if let Some(index) = clicked_index {
            if self.selected_asset != Some(index) {
                self.selected_asset = Some(index);
                self.asset_changed = true;
            }
        }
    }

    fn display_right_panel(&mut self, ui: &mut egui::Ui) {
        if let Some(asset_handler) = self.current_asset_handler.as_mut() {
            asset_handler.display_right_panel(ui);
            if self.selected_asset.is_some_and(|id| id < self.assets.len()) {
                ui.separator();
                ui.heading("Export Asset");
                ui.add_space(5.0);
                if ui
                    .add_sized(
                        [150.0, 40.0],
                        egui::Button::new("Export Current Asset WITH Asset Header"),
                    )
                    .clicked()
                {
                    let maybe_data = self
                        .get_asset_data(true)
                        .map(|asset_data| asset_data.to_vec());

                    if let Some(data) = maybe_data {
                        self.export_asset(data);
                    }
                };
                if ui
                    .add_sized(
                        [150.0, 40.0],
                        egui::Button::new("Export Current Asset WITHOUT Asset Header"),
                    )
                    .clicked()
                {
                    let maybe_data = self
                        .get_asset_data(false)
                        .map(|asset_data| asset_data.to_vec());

                    if let Some(data) = maybe_data {
                        self.export_asset(data);
                    }
                };
            }
        }
    }

    fn display_centre_panel(&mut self, ui: &mut egui::Ui) {
        let Some(index) = self.selected_asset.filter(|&i| i < self.assets.len()) else {
            ui.vertical_centered(|ui| {
                ui.heading(self.root_label.as_str());
                ui.add_space(5.0);
                ui.separator();
            });
            ui.strong("Total Number of Assets:");
            ui.label(format!("{}", self.assets.len()));
            ui.add_space(10.0);
            egui::Grid::new("asset_counts_grid")
                .num_columns(2)
                .striped(true)
                .min_col_width(120.0)
                .show(ui, |ui| {
                    ui.strong("Asset Type");
                    ui.strong("Count");
                    ui.end_row();

                    for t in &self.found_asset_types {
                        let count = self.asset_counts[t];
                        ui.label(format!(
                            "{} {}",
                            crate::asset_handlers::assets_common::AssetType::get_icon(t),
                            crate::asset_handlers::assets_common::AssetType::get_name(t)
                        ));
                        ui.label(count.to_string());
                        ui.end_row();
                    }
                });
            return;
        };
        let header = &self.assets[index];
        let extra_count = header.asset_extra_data_size / 4;

        if let Some(asset_data) = self.get_asset_data(true) {
            ui.vertical_centered(|ui| {
                ui.add_space(5.0);
                ui.heading(format!("Asset at Offset {:#X}", header.asset_offset));
                ui.add_space(5.0);
                ui.separator();
            });

            ui.add_space(5.0);
            ui.horizontal_top(|ui| {
                egui::Grid::new("header_data_grid")
                    .num_columns(2)
                    .striped(true)
                    .min_col_width(150.0)
                    .show(ui, |ui| {
                        ui.strong("Asset Header Data");
                        ui.end_row();

                        ui.label("Index");
                        let index_val = u32::from_le_bytes(asset_data[0..4].try_into().unwrap());

                        ui.label(format!("{:#X}", index_val));
                        ui.end_row();

                        ui.label("Size (bytes)");
                        ui.label(header.asset_size.to_string());
                        ui.end_row();

                        ui.label("Type");
                        ui.label(crate::asset_handlers::assets_common::AssetType::get_name(
                            &header.asset_type,
                        ));
                        ui.end_row();

                        ui.label("Extra Data Count");
                        ui.label(extra_count.to_string());
                        ui.end_row();
                    });

                if extra_count > 0 {
                    ui.add_space(10.0);
                    egui::Grid::new("header_extra_data_grid")
                        .num_columns(2)
                        .striped(true)
                        .min_col_width(150.0)
                        .show(ui, |ui| {
                            ui.strong("Extra Data");
                            ui.end_row();

                            for i in 0..extra_count {
                                ui.label((i + 1).to_string());

                                let start = crate::asset_handlers::assets_common::ASSET_HEADER_SIZE
                                    + (i * 4);
                                let end = start + 4;

                                ui.label(format!(
                                    "{:#X}",
                                    i32::from_le_bytes(asset_data[start..end].try_into().unwrap())
                                ));
                                ui.end_row();
                            }
                        });
                }
            });

            ui.add_space(10.0);
            ui.separator();
        }

        if let Some(h) = self.current_asset_handler.as_mut() {
            h.display_centre_panel(ui);
        } else {
            self.current_asset_handler = Some(self.create_asset_handler(header));
        }
    }
}

impl RDTHandler {
    fn asset_reference(
        data: &[u8],
        asset: &crate::asset_handlers::assets_common::AssetHeader,
    ) -> Option<u32> {
        let end = asset.asset_offset.checked_add(4)?;
        Some(u32::from_le_bytes(
            data.get(asset.asset_offset..end)?.try_into().ok()?,
        ))
    }

    fn asset_extra_data<'a>(
        data: &'a [u8],
        asset: &crate::asset_handlers::assets_common::AssetHeader,
    ) -> Option<&'a [u8]> {
        let start = asset
            .asset_offset
            .checked_add(crate::asset_handlers::assets_common::ASSET_HEADER_SIZE)?;
        let end = start.checked_add(asset.asset_extra_data_size)?;
        data.get(start..end)
    }

    fn asset_payload_offset(
        asset: &crate::asset_handlers::assets_common::AssetHeader,
    ) -> Option<usize> {
        asset
            .asset_offset
            .checked_add(crate::asset_handlers::assets_common::ASSET_HEADER_SIZE)?
            .checked_add(asset.asset_extra_data_size)
    }

    fn asset_payload<'a>(
        data: &'a [u8],
        asset: &crate::asset_handlers::assets_common::AssetHeader,
    ) -> Option<&'a [u8]> {
        let start = Self::asset_payload_offset(asset)?;
        let end = start.checked_add(asset.asset_size)?;
        data.get(start..end)
    }

    pub fn new(file: std::rc::Rc<std::cell::RefCell<crate::PsyFile>>) -> Self {
        let assets = Self::parse_assets(&file.borrow().buffer);
        let asset_indices_by_reference = {
            let file_data = file.borrow();
            let mut indices = std::collections::HashMap::new();
            for (index, asset) in assets.iter().enumerate() {
                if let Some(reference) = Self::asset_reference(&file_data.buffer, asset) {
                    indices.entry(reference).or_insert(index);
                }
            }
            indices
        };
        let rda_indices = Self::parse_rda_indices(&file.borrow().buffer, &assets);
        let mut asset_counts = std::collections::HashMap::new();
        for header in &assets {
            *asset_counts.entry(header.asset_type).or_insert(0) += 1;
        }

        let mut sorted_asset_types: Vec<_> = asset_counts.keys().copied().collect();
        sorted_asset_types.sort_by(|a, b| {
            crate::asset_handlers::assets_common::AssetType::get_name(a)
                .cmp(crate::asset_handlers::assets_common::AssetType::get_name(b))
        });

        let root_label = format!(
            "{} {}",
            crate::gui_common::ICON_FILE_CABINET,
            file.borrow().metadata.name
        );
        Self {
            assets,
            asset_changed: true,
            asset_counts,
            asset_indices_by_reference,
            current_asset_handler: None,
            export_data: Vec::new(),
            export_dialog: egui_file_dialog::FileDialog::new()
                .allow_path_edit_to_save_file_without_extension(true)
                .as_modal(true)
                .default_pos(egui::Pos2::new(10.0, 10.0))
                .title("Export Current Asset...")
                .allow_file_overwrite(true)
                .default_file_name("Untitled"),
            file,
            root_label,
            selected_asset: None,
            rda_indices,
            found_asset_types: sorted_asset_types,
            asset_type_filter: Vec::new(),
            filter_text: "".to_string(),
        }
    }

    pub fn parse_assets(data: &[u8]) -> Vec<crate::asset_handlers::assets_common::AssetHeader> {
        let mut minimal = Vec::new();
        let mut asset_offset = 0;

        while asset_offset < data.len() {
            while asset_offset < data.len()
                && (data[asset_offset] == 0x00 || data[asset_offset] == 0x55)
            {
                asset_offset += 1;
            }
            if asset_offset + crate::asset_handlers::assets_common::ASSET_HEADER_SIZE > data.len() {
                break;
            }

            let extra_size = (u16::from_le_bytes([data[asset_offset + 16], data[asset_offset + 17]])
                as usize)
                * 4;

            let asset_size = u32::from_le_bytes([
                data[asset_offset + 4],
                data[asset_offset + 5],
                data[asset_offset + 6],
                data[asset_offset + 7],
            ]) as usize;

            let Some(total_len) = crate::asset_handlers::assets_common::ASSET_HEADER_SIZE
                .checked_add(extra_size)
                .and_then(|length| length.checked_add(asset_size))
            else {
                break;
            };
            if total_len > data.len() - asset_offset {
                break;
            }

            minimal.push((asset_offset, asset_size, extra_size));
            asset_offset += total_len;
        }

        minimal
            .into_par_iter()
            .map(|(asset_offset, asset_size, extra_size)| {
                let asset_class_id =
                    i16::from_le_bytes([data[asset_offset + 14], data[asset_offset + 15]]);
                let mut asset_type =
                    crate::asset_handlers::assets_common::AssetType::from_i16(asset_class_id);
                let payload_offset = asset_offset
                    + crate::asset_handlers::assets_common::ASSET_HEADER_SIZE
                    + extra_size;

                if asset_type == crate::asset_handlers::assets_common::AssetType::Audio
                    && asset_size > 4
                    && &data[payload_offset..payload_offset + 4] == b"RIFF"
                {
                    asset_type = crate::asset_handlers::assets_common::AssetType::Riff;
                }
                if asset_type == crate::asset_handlers::assets_common::AssetType::Audio
                    && asset_size > 6
                    && &data[payload_offset..payload_offset + 6] == b"SFXSTR"
                {
                    asset_type = crate::asset_handlers::assets_common::AssetType::Sfxstr;
                }

                crate::asset_handlers::assets_common::AssetHeader {
                    asset_name: format!(
                        "{} {:#X}",
                        crate::asset_handlers::assets_common::AssetType::get_icon(&asset_type),
                        asset_offset
                    ),
                    asset_offset,
                    asset_size,
                    asset_type,
                    asset_extra_data_size: extra_size,
                }
            })
            .collect()
    }

    fn parse_rda_indices(
        data: &[u8],
        assets: &[crate::asset_handlers::assets_common::AssetHeader],
    ) -> Vec<Vec<u32>> {
        const RDA_HEADER_SIZE: usize = 16;
        use crate::asset_handlers::assets_common::AssetType;

        assets
            .iter()
            .filter(|asset| asset.asset_type == AssetType::Rda)
            .filter_map(|asset| {
                let payload = Self::asset_payload(data, asset)?;
                if payload.len() < RDA_HEADER_SIZE || &payload[..4] != b"RDA2" {
                    return None;
                }

                let count = i32::from_le_bytes(payload[8..12].try_into().ok()?);
                let count = usize::try_from(count).ok()?;
                let entries_size = count.checked_mul(4)?;
                let expected_size = RDA_HEADER_SIZE.checked_add(entries_size)?;
                if expected_size != payload.len() {
                    return None;
                }

                Some(
                    payload[RDA_HEADER_SIZE..]
                        .chunks_exact(4)
                        .map(|entry| u32::from_le_bytes(entry.try_into().unwrap()))
                        .collect(),
                )
            })
            .collect()
    }

    fn resolve_texture_assets(
        &self,
        descriptor: &crate::asset_handlers::assets_common::AssetHeader,
    ) -> (
        Option<&crate::asset_handlers::assets_common::AssetHeader>,
        Option<&crate::asset_handlers::assets_common::AssetHeader>,
    ) {
        let (slots, descriptor_reference) = {
            let file = self.file.borrow();
            let descriptor_reference = Self::asset_reference(&file.buffer, descriptor);

            // The extra data lists payload offsets of 16-bit RDA slot values.
            let slots = match (
                Self::asset_payload(&file.buffer, descriptor),
                Self::asset_extra_data(&file.buffer, descriptor),
            ) {
                (Some(payload), Some(extra_data)) => extra_data
                    .chunks_exact(4)
                    .filter_map(|entry| {
                        let offset =
                            u32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]) as usize;
                        let end = offset.checked_add(2)?;
                        let slot = payload.get(offset..end)?;
                        Some(u16::from_le_bytes([slot[0], slot[1]]) as usize)
                    })
                    .collect(),
                _ => Vec::new(),
            };
            (slots, descriptor_reference)
        };

        if !slots.is_empty() {
            for table in self.rda_indices.iter().filter(|table| {
                descriptor_reference.is_some_and(|reference| table.contains(&reference))
            }) {
                for slot_adjustment in [0, 1] {
                    if let Some((plane, palette)) = Self::resolve_texture_assets_from_slots(
                        &self.assets,
                        &self.asset_indices_by_reference,
                        table,
                        &slots,
                        slot_adjustment,
                    ) {
                        return (Some(plane), Some(palette));
                    }
                }
            }
        }

        (None, None)
    }

    fn resolve_tex_references(
        &self,
        descriptor: &crate::asset_handlers::assets_common::AssetHeader,
    ) -> Option<(
        &crate::asset_handlers::assets_common::AssetHeader,
        &crate::asset_handlers::assets_common::AssetHeader,
    )> {
        let file = self.file.borrow();
        let payload = Self::asset_payload(&file.buffer, descriptor)?;
        let reference_at = |offset| {
            let bytes = payload.get(offset..offset + 4)?;
            Some(u32::from_le_bytes(bytes.try_into().ok()?))
        };
        let references = [reference_at(8)?, reference_at(12)?];
        Self::texture_assets_from_references(&self.assets, references)
    }

    fn texture_plane_matches_descriptor(
        data: &[u8],
        descriptor: &crate::asset_handlers::assets_common::AssetHeader,
        plane: &crate::asset_handlers::assets_common::AssetHeader,
    ) -> bool {
        let Some(plane_header) = Self::asset_payload(data, plane)
            .and_then(crate::asset_handlers::assets_common::parse_plane_header)
        else {
            return false;
        };
        if plane_header.magic != 1 {
            return false;
        }

        let Some(extra_data) = Self::asset_extra_data(data, descriptor) else {
            return true;
        };
        let Some(dimensions) = extra_data.get(..4) else {
            return true;
        };
        let width = u16::from_le_bytes([dimensions[0], dimensions[1]]);
        let height = u16::from_le_bytes([dimensions[2], dimensions[3]]);
        width == 0 || height == 0 || (plane_header.width == width && plane_header.height == height)
    }

    fn texture_assets_for_preview<'a>(
        &'a self,
        asset: &'a crate::asset_handlers::assets_common::AssetHeader,
    ) -> (
        Option<&'a crate::asset_handlers::assets_common::AssetHeader>,
        Option<&'a crate::asset_handlers::assets_common::AssetHeader>,
    ) {
        // ATX texture groups carry their palette and plane alongside the TEX descriptor.
        if let Some((plane, palette)) = Self::adjacent_texture_assets(&self.assets, asset) {
            let file = self.file.borrow();
            if Self::texture_plane_matches_descriptor(&file.buffer, asset, plane) {
                return (Some(plane), Some(palette));
            }
        }

        if let Some((plane, palette)) = self.resolve_tex_references(asset) {
            let file = self.file.borrow();
            if Self::texture_plane_matches_descriptor(&file.buffer, asset, plane) {
                return (Some(plane), Some(palette));
            }
        }

        let resolved_assets = self.resolve_texture_assets(asset);
        if let Some(plane) = resolved_assets.0 {
            let file = self.file.borrow();
            if Self::texture_plane_matches_descriptor(&file.buffer, asset, plane) {
                return resolved_assets;
            }
        }

        (None, None)
    }

    fn adjacent_texture_assets<'a>(
        assets: &'a [crate::asset_handlers::assets_common::AssetHeader],
        descriptor: &crate::asset_handlers::assets_common::AssetHeader,
    ) -> Option<(
        &'a crate::asset_handlers::assets_common::AssetHeader,
        &'a crate::asset_handlers::assets_common::AssetHeader,
    )> {
        use crate::asset_handlers::assets_common::AssetType;

        let index = assets
            .iter()
            .position(|candidate| candidate.asset_offset == descriptor.asset_offset)?;
        let palette = assets.get(index.checked_add(1)?)?;
        let plane = assets.get(index.checked_add(2)?)?;
        (palette.asset_type == AssetType::Pal && plane.asset_type == AssetType::Bmp)
            .then_some((plane, palette))
    }

    fn texture_assets_from_references<'a>(
        assets: &'a [crate::asset_handlers::assets_common::AssetHeader],
        references: [u32; 2],
    ) -> Option<(
        &'a crate::asset_handlers::assets_common::AssetHeader,
        &'a crate::asset_handlers::assets_common::AssetHeader,
    )> {
        use crate::asset_handlers::assets_common::AssetType;

        let (mut plane, mut palette) = (None, None);
        for reference in references {
            let Some(asset) = assets.get(reference as usize) else {
                continue;
            };
            match asset.asset_type {
                AssetType::Bmp if plane.is_none() => plane = Some(asset),
                AssetType::Pal if palette.is_none() => palette = Some(asset),
                AssetType::Tex => {
                    if let Some((referenced_plane, referenced_palette)) =
                        Self::adjacent_texture_assets(assets, asset)
                    {
                        plane.get_or_insert(referenced_plane);
                        palette.get_or_insert(referenced_palette);
                    }
                }
                _ => {}
            }
        }
        Some((plane?, palette?))
    }

    fn resolve_texture_assets_from_slots<'a>(
        assets: &'a [crate::asset_handlers::assets_common::AssetHeader],
        asset_indices_by_reference: &std::collections::HashMap<u32, usize>,
        table: &[u32],
        slots: &[usize],
        slot_adjustment: usize,
    ) -> Option<(
        &'a crate::asset_handlers::assets_common::AssetHeader,
        &'a crate::asset_handlers::assets_common::AssetHeader,
    )> {
        use crate::asset_handlers::assets_common::AssetType;

        let (mut plane, mut palette) = (None, None);
        for slot in slots {
            let Some(reference) = slot.checked_add(slot_adjustment).and_then(|i| table.get(i))
            else {
                continue;
            };
            let Some(index) = asset_indices_by_reference.get(reference) else {
                continue;
            };
            let Some(asset) = assets.get(*index) else {
                continue;
            };

            match asset.asset_type {
                AssetType::Bmp if plane.is_none() => plane = Some(asset),
                AssetType::Pal if palette.is_none() => palette = Some(asset),
                _ => {}
            }
        }
        Some((plane?, palette?))
    }

    #[inline(always)]
    pub fn get_asset_data(&self, include_header: bool) -> Option<std::cell::RefMut<'_, [u8]>> {
        let header = self.assets.get(self.selected_asset?)?;
        let payload_start = Self::asset_payload_offset(header)?;
        let payload_end = payload_start + header.asset_size;
        let start = if include_header {
            header.asset_offset
        } else {
            payload_start
        };
        let end = payload_end;

        let file_ref = self.file.borrow_mut();
        Some(std::cell::RefMut::map(file_ref, |f| {
            &mut f.buffer[start..end]
        }))
    }

    fn export_asset(&mut self, data: Vec<u8>) {
        self.export_data = data;
        self.export_dialog.save_file();
    }

    fn create_asset_handler(
        &self,
        asset: &crate::asset_handlers::assets_common::AssetHeader,
    ) -> Box<dyn crate::asset_handlers::assets_common::AssetHandler> {
        use crate::asset_handlers::assets_common::AssetType;

        let base_offset =
            Self::asset_payload_offset(asset).expect("parsed asset payload range is valid");

        match asset.asset_type {
            AssetType::Atx => {
                let frame_indices = {
                    let file = self.file.borrow();
                    Self::asset_extra_data(&file.buffer, asset)
                        .map(|extra_data| {
                            crate::asset_handlers::atx::AtxHandler::referenced_asset_indices(
                                extra_data,
                                self.assets.len(),
                            )
                        })
                        .unwrap_or_default()
                };
                let mut frames = Vec::new();

                for index in frame_indices {
                    let Some(frame_asset) = self.assets.get(index) else {
                        continue;
                    };
                    if frame_asset.asset_type != AssetType::Tex {
                        continue;
                    }

                    let (plane_asset, palette_asset) = self.texture_assets_for_preview(frame_asset);
                    let asset_data =
                        |candidate: Option<&crate::asset_handlers::assets_common::AssetHeader>| {
                            candidate.map(|candidate| {
                                (
                                    Self::asset_payload_offset(candidate)
                                        .expect("parsed asset payload range is valid"),
                                    candidate.asset_size,
                                )
                            })
                        };

                    let file = self.file.borrow();
                    let texture = crate::asset_handlers::tex::TexHandler::new(
                        &file.buffer,
                        asset_data(plane_asset),
                        asset_data(palette_asset),
                    );
                    if let Some(image) = texture.decoded_color_image() {
                        frames.push((index, image));
                    }
                }

                Box::new(crate::asset_handlers::atx::AtxHandler::new(frames))
            }

            AssetType::Bmp => {
                let file = self.file.borrow();
                Box::new(crate::asset_handlers::bmp::BmpHandler::new(
                    &file.buffer,
                    (base_offset, asset.asset_size),
                ))
            }

            AssetType::Img => Box::new(crate::asset_handlers::img::IMGHandler::new(
                self.file.clone(),
                base_offset,
                asset.asset_size,
            )),

            AssetType::Pal => Box::new(crate::asset_handlers::pal::PALHandler::new(
                self.file.clone(),
                base_offset,
                asset.asset_size,
            )),

            AssetType::Rda => Box::new(crate::asset_handlers::rda::RDAHandler::new(
                self.file.clone(),
                base_offset,
            )),

            AssetType::Riff => Box::new(crate::asset_handlers::riff::RIFFHandler::new(
                self.file.clone(),
                base_offset,
                asset.asset_size,
            )),

            AssetType::Sfxstr => Box::new(crate::asset_handlers::sfxstr::SFXSTRHandler::new(
                self.file.clone(),
                base_offset,
                asset.asset_size,
            )),

            AssetType::Tex => {
                let (plane_asset, palette_asset) = self.texture_assets_for_preview(asset);

                let asset_data =
                    |candidate: Option<&crate::asset_handlers::assets_common::AssetHeader>| {
                        candidate.map(|candidate| {
                            (
                                Self::asset_payload_offset(candidate)
                                    .expect("parsed asset payload range is valid"),
                                candidate.asset_size,
                            )
                        })
                    };

                let file = self.file.borrow();
                Box::new(crate::asset_handlers::tex::TexHandler::new(
                    &file.buffer,
                    asset_data(plane_asset),
                    asset_data(palette_asset),
                ))
            }

            _ => Box::new(crate::asset_handlers::default::DefaultHandler::new()),
        }
    }

    fn highlight_text(name: &str, needle: &str) -> String {
        if needle.is_empty() {
            return name.to_owned();
        }

        if let Some(pos) = name.to_lowercase().find(needle) {
            let end = pos + needle.len();

            let mut out = String::with_capacity(name.len() + 2);

            out.push_str(&name[..pos]);
            out.push('[');
            out.push_str(&name[pos..end]);
            out.push(']');
            out.push_str(&name[end..]);

            out
        } else {
            name.to_owned()
        }
    }
}
