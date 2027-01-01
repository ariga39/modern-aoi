use super::*;
use crate::session::TitleProjection;
use std::collections::BTreeSet;
#[derive(Debug, PartialEq, Eq)]
pub enum ContractViolation {
    DuplicateId(String),
    MissingList(String),
    MissingVariant(String),
    MissingValue(String),
    EmptyAction(String),
    InvalidRole(String),
}

fn id(node: &NodeKind) -> &str {
    match node {
        NodeKind::Sprite { id, .. }
        | NodeKind::SpriteButton { id, .. }
        | NodeKind::Repeated { id, .. }
        | NodeKind::Variant { id, .. }
        | NodeKind::RangeSlider { id, .. }
        | NodeKind::TimelineTrack { id, .. }
        | NodeKind::NineSlicePopup { id, .. }
        | NodeKind::ScrollList { id, .. }
        | NodeKind::DigitStrip { id, .. }
        | NodeKind::TextBox { id, .. }
        | NodeKind::ModalDim { id, .. }
        | NodeKind::StreamerPlaceholder { id, .. } => id,
    }
}

/// Popup text and buttons share one sibling scope in the loader.
fn walk<'a>(
    nodes: impl IntoIterator<Item = &'a NodeKind>,
    projection: Option<&TitleProjection>,
    owner: Option<&'a str>,
    active: bool,
    visit: &mut impl FnMut(&'a NodeKind, Option<&'a str>, bool, bool),
) {
    let mut ids = BTreeSet::new();
    for n in nodes {
        visit(n, owner, active, !ids.insert(id(n)));
        match n {
            NodeKind::Repeated {
                list_key,
                item_template,
                ..
            }
            | NodeKind::ScrollList {
                list_key,
                item_template,
                ..
            } => walk(item_template, projection, Some(list_key), active, visit),
            NodeKind::Variant {
                state_key,
                variants,
                ..
            } => {
                for (key, children) in variants {
                    let selected =
                        projection.is_none_or(|p| p.variants.get(state_key) == Some(key));
                    walk(children, projection, owner, active && selected, visit);
                }
            }
            NodeKind::NineSlicePopup {
                buttons, text_box, ..
            } => walk(
                buttons.iter().chain(text_box.as_deref()),
                projection,
                owner,
                active,
                visit,
            ),
            _ => {}
        }
    }
}

pub(crate) fn permits_item(
    bp: &ScreenBlueprint,
    p: &TitleProjection,
    target: &str,
    list: &str,
) -> bool {
    let mut bound = false;
    let mut allowed = false;
    walk(
        &bp.nodes,
        Some(p),
        None,
        true,
        &mut |node, owner, active, _| {
            let binds = match node {
                NodeKind::SpriteButton {
                    action_target,
                    hover_target,
                    ..
                } => action_target == target || hover_target.as_deref() == Some(target),
                NodeKind::RangeSlider { commit_target, .. } => commit_target == target,
                NodeKind::NineSlicePopup {
                    input_box: Some(input),
                    ..
                } => input.commit_target == target,
                _ => false,
            };
            if let Some(key) = owner
                && binds
            {
                bound = true;
                allowed |= active && key == list;
            }
        },
    );
    !bound || allowed
}

pub fn validate_blueprint_contract(
    bp: &ScreenBlueprint,
    p: &TitleProjection,
) -> Vec<ContractViolation> {
    use ContractViolation::*;
    let mut errors = vec![];
    let roles = &bp.roles;
    let mut dialogue_found = false;
    let mut missing_alpha: BTreeSet<_> = roles.alpha_nodes.iter().map(String::as_str).collect();
    walk(
        &bp.nodes,
        Some(p),
        None,
        true,
        &mut |node, owner, active, duplicate| {
            missing_alpha.remove(id(node));
            if let NodeKind::TextBox { id, text_key, .. } = node
                && roles.dialogue_box.as_ref() == Some(id)
                && roles
                    .dialogue_value_key
                    .as_ref()
                    .is_none_or(|key| key == text_key)
            {
                dialogue_found = true;
            }
            if duplicate {
                errors.push(DuplicateId(id(node).into()))
            }
            if !active {
                return;
            }
            if let NodeKind::SpriteButton { action_target, .. } = node
                && action_target.trim().is_empty()
            {
                errors.push(EmptyAction(id(node).into()))
            }
            match node {
                NodeKind::Repeated { list_key, .. } | NodeKind::ScrollList { list_key, .. }
                    if !p.lists.contains_key(list_key) =>
                {
                    errors.push(MissingList(list_key.clone()))
                }
                NodeKind::Variant { state_key, .. } if !p.variants.contains_key(state_key) => {
                    errors.push(MissingVariant(state_key.clone()))
                }
                NodeKind::RangeSlider { value_key, .. } if !p.values.contains_key(value_key) => {
                    errors.push(MissingValue(value_key.clone()))
                }
                NodeKind::Sprite {
                    crop:
                        CropMode::Cell {
                            index_key: value_key,
                            ..
                        },
                    ..
                }
                | NodeKind::SpriteButton {
                    crop:
                        CropMode::Cell {
                            index_key: value_key,
                            ..
                        },
                    ..
                } if !(p.values.contains_key(value_key)
                    || owner.is_some() && value_key.starts_with('$')) =>
                {
                    errors.push(MissingValue(value_key.clone()))
                }
                _ => {}
            }
        },
    );
    if let Some(key) = &roles.dialogue_box
        && !dialogue_found
    {
        errors.push(InvalidRole(key.clone()));
    }
    errors.extend(missing_alpha.into_iter().map(|key| InvalidRole(key.into())));
    if let Some(key) = &roles.choice_list
        && !p.lists.contains_key(key)
        && !errors.contains(&MissingList(key.clone()))
    {
        errors.push(MissingList(key.clone()));
    }
    errors
}

pub fn find_coord_baked_keys(bp: &ScreenBlueprint) -> Vec<String> {
    let mut keys = BTreeSet::new();
    let mut check = |key: &str| {
        let mut parts = key.rsplitn(3, '_');
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        if parts.next().is_some_and(digits)
            && parts.next().is_some_and(digits)
            && parts.next().is_some()
        {
            keys.insert(key.to_owned());
        }
    };
    walk(&bp.nodes, None, None, true, &mut |n, _, _, _| match n {
        NodeKind::Repeated { list_key, .. } | NodeKind::ScrollList { list_key, .. } => {
            check(list_key)
        }
        NodeKind::Variant { state_key, .. } => check(state_key),
        NodeKind::RangeSlider { value_key, .. } | NodeKind::DigitStrip { value_key, .. } => {
            check(value_key)
        }
        NodeKind::TextBox { text_key, .. } => check(text_key),
        NodeKind::NineSlicePopup {
            input_box: Some(input),
            ..
        } => check(&input.value_key),
        NodeKind::Sprite { crop, .. } | NodeKind::SpriteButton { crop, .. } => match crop {
            CropMode::Cell { index_key, .. } => check(index_key),
            CropMode::ButtonStates {
                active: Some(a), ..
            } => check(&a.value_key),
            _ => {}
        },
        _ => {}
    });
    keys.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::controls::SpriteBtn;
    #[test]
    fn roles_require_a_matching_text_box_backing_and_list() {
        use ContractViolation::*;
        let mut scene = scene::SceneBuilder::new("reader", (100, 100));
        scene.roles(ScreenRoles {
            dialogue_box: Some("body".into()),
            dialogue_value_key: Some("body".into()),
            alpha_nodes: vec!["paper".into()],
            choice_list: Some("options".into()),
            ..Default::default()
        });
        let mut bp = scene.build();
        let mut p = TitleProjection::default();
        assert_eq!(
            validate_blueprint_contract(&bp, &p),
            [
                InvalidRole("body".into()),
                InvalidRole("paper".into()),
                MissingList("options".into())
            ]
        );
        bp.nodes
            .push(variant("paper", "on", vec![text("body", [0; 4], 12, 1)], 0));
        p.variants.insert("paper".into(), "off".into());
        p.lists.insert("options".into(), vec![]);
        assert!(validate_blueprint_contract(&bp, &p).is_empty());
        bp.roles.dialogue_value_key = Some("wrong".into());
        assert_eq!(
            validate_blueprint_contract(&bp, &p),
            [InvalidRole("body".into())]
        );
    }

    #[test]
    fn inactive_owner_cannot_authorize_a_different_page() {
        let button = SpriteBtn::new(
            "select",
            MediaId {
                archive: "art".into(),
                entry: "item".into(),
            },
            "choose",
        )
        .node(0);
        let json = serde_json::to_value(&button).unwrap();
        assert!(json.get("hover_target").is_none());
        let button: NodeKind = serde_json::from_value(json).unwrap();
        let page = NodeKind::Repeated {
            id: "page".into(),
            list_key: "items".into(),
            layout: RepeatedLayout::ExplicitItems(vec![[0., 0.]]),
            item_template: vec![button],
            z: 0,
        };
        let bp = ScreenBlueprint {
            roles: Default::default(),
            screen_id: "screen".into(),
            canvas: (100, 100),
            nodes: vec![variant("panel", "open", vec![page], 0)],
        };
        let mut p = TitleProjection::default();
        p.variants.insert("panel".into(), "closed".into());
        assert!(!permits_item(&bp, &p, "choose", "items"));
        assert!(permits_item(&bp, &p, "direct", "catalog"));
        p.variants.insert("panel".into(), "open".into());
        assert!(permits_item(&bp, &p, "choose", "items"));
        assert!(!permits_item(&bp, &p, "choose", "catalog"));
    }
}
