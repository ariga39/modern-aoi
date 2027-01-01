use super::{
    controls::{SpriteBtn, TabStrip},
    scene::UiComponent,
    *,
};
pub enum Navigation {
    Tabs(TabStrip),
    Buttons(Box<[SpriteBtn; 2]>),
}

pub struct PagedGrid {
    pub origin_x: i32,
    pub origin_y: i32,
    pub cols: u32,
    pub cell_w: i32,
    pub cell_h: i32,
    pub list_key: String,
    pub item_template: Vec<NodeKind>,
    pub navigation: Option<Navigation>,
}

impl UiComponent for PagedGrid {
    fn build(self, z: i32) -> Vec<NodeKind> {
        let mut nodes = vec![NodeKind::Repeated {
            id: self.list_key.clone(),
            layout: RepeatedLayout::Grid {
                origin_x: self.origin_x,
                origin_y: self.origin_y,
                cols: self.cols,
                cell_w: self.cell_w,
                cell_h: self.cell_h,
            },
            list_key: self.list_key,
            item_template: self.item_template,
            z,
        }];
        match self.navigation {
            Some(Navigation::Tabs(t)) => nodes.extend(t.build(z + 1)),
            Some(Navigation::Buttons(pair)) => nodes.push(variant(
                "pages",
                "on",
                pair.into_iter().map(|b| b.node(0)).collect(),
                z + 1,
            )),
            None => {}
        }
        nodes
    }
}

pub struct ScrollPanel {
    pub rect: Rect,
    pub row_height: u32,
    pub list_key: String,
    pub item_template: Vec<NodeKind>,
}

impl UiComponent for ScrollPanel {
    fn build(self, z: i32) -> Vec<NodeKind> {
        vec![NodeKind::ScrollList {
            id: self.list_key.clone(),
            list_key: self.list_key,
            rect: self.rect,
            row_height: self.row_height,
            item_template: self.item_template,
            z,
        }]
    }
}
