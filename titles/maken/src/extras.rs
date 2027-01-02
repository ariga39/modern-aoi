use super::*;
use aoi_assets::obj::Cell;
use aoi_core::session::ListItem;

impl Data {
    pub(super) fn extras(
        &self,
        name: &str,
        profile: &Profile,
        policy: &StreamerPolicy,
    ) -> Vec<ListItem> {
        let mut items = vec![];

        match name {
            "ExtraSound" => {
                for (id, file) in &self.media.music {
                    let label = if policy.active { "[Hidden]" } else { file };
                    let mut item = ListItem::new(id.to_string(), "music", label);
                    item.enabled = !policy.active;
                    items.push(item);
                }
            }
            "ExtraUnit" => {
                if let Some(table) = self.tables.get("unit.obj") {
                    for (i, row) in table.rows().enumerate() {
                        if matches!(row.get(10), Some(Cell::Int(value)) if *value != 0) {
                            let mut item = ListItem::new(i.to_string(), "unit", "???");
                            let id = campaign::int(row, 0);
                            if !policy.active
                                && profile.global.title_global["units"][id.to_string()]
                                    .as_i64()
                                    .is_some_and(|n| n > 0)
                            {
                                item = ListItem::new(i.to_string(), "unit", campaign::name(row, 1));
                            } else {
                                item.enabled = false;
                            }
                            items.push(item);
                        }
                    }
                }
            }
            "ExtraCG" => {
                let mut seen = std::collections::BTreeSet::new();
                for row in self.tables["excg.obj"].rows() {
                    let Cell::Text(file) = &row[0] else { continue };
                    let file = host::image(file);
                    if !self.media.thumbnails.contains(&file) || !seen.insert(file.clone()) {
                        continue;
                    }
                    let mut item = ListItem::new(&file, "cg", format!("CG {}", items.len() + 1));
                    item.enabled = !policy.active
                        && self
                            .cg_flags
                            .get(&file)
                            .is_some_and(|&id| super::flow::flag(profile, id.into()));
                    if item.enabled {
                        item.thumbnail = Some(screens::media("sam", &file));
                    }
                    items.push(item);
                }
            }
            "ExtraEvnt" => {
                let mut seen = std::collections::BTreeSet::new();
                for table in ["exevnta.obj", "exevntb.obj"] {
                    for row in self.tables[table].rows() {
                        let [
                            Cell::Text(label),
                            Cell::Int(id),
                            Cell::Int(flag),
                            Cell::Int(check_read),
                            Cell::Text(source),
                            Cell::Int(source_index),
                            Cell::Text(file),
                            Cell::Int(index),
                            Cell::Text(image),
                            _,
                        ] = row
                        else {
                            continue;
                        };
                        if *id < 0 || file == "*" || *index < 0 {
                            continue;
                        }
                        let file = file.to_lowercase();
                        let event = format!("{file}/{index}");
                        if !seen.insert(event.clone())
                            || self
                                .program
                                .get(&file)
                                .and_then(|entries| entries.get(*index as usize))
                                .is_none()
                        {
                            continue;
                        }
                        let source = if source == "*" {
                            event.clone()
                        } else {
                            format!("{}/{source_index}", source.to_lowercase())
                        };
                        let image = host::image(image);
                        let mut item = ListItem::new(
                            &event,
                            "event",
                            if policy.active { "[Hidden]" } else { label },
                        );
                        item.enabled = !policy.active
                            && ((*flag >= 0 && super::flow::flag(profile, *flag as u32))
                                || (*check_read != 0
                                    && profile.global.title_global["events"][source]["started"]
                                        == true));
                        if item.enabled && self.media.thumbnails.contains(&image) {
                            item.thumbnail = Some(screens::media("sam", &image));
                        }
                        items.push(item);
                    }
                }
            }
            _ => {}
        }
        items
    }
}
