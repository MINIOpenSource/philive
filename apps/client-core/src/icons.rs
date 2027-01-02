use crate::scene::TEX_ICON_BACK;
use anyhow::Result;
use macroquad::texture::load_texture;
use prpr::ext::SafeTexture;

pub struct Icons {
    pub icon: SafeTexture,
    pub play: SafeTexture,
    pub respack: SafeTexture,
    pub settings: SafeTexture,
    pub back: SafeTexture,
    pub lang: SafeTexture,
    pub info: SafeTexture,
    pub delete: SafeTexture,
    pub menu: SafeTexture,
    pub edit: SafeTexture,
    pub close: SafeTexture,
    pub search: SafeTexture,
    pub order: SafeTexture,
    pub r#mod: SafeTexture,
    pub star: SafeTexture,
    pub star_outline: SafeTexture,
    pub plus: SafeTexture,
    pub select: SafeTexture,
    pub export: SafeTexture,
}

impl Icons {
    pub async fn new() -> Result<Self> {
        Ok(Self {
            icon: load_texture("icon.png").await?.into(),
            play: load_texture("resume.png").await?.into(),
            respack: load_texture("respack.png").await?.into(),
            settings: load_texture("settings.png").await?.into(),
            lang: load_texture("language.png").await?.into(),
            back: TEX_ICON_BACK.with(|it| it.borrow().clone().unwrap()),
            info: load_texture("info.png").await?.into(),
            delete: load_texture("delete.png").await?.into(),
            menu: load_texture("menu.png").await?.into(),
            edit: load_texture("edit.png").await?.into(),
            close: load_texture("close.png").await?.into(),
            search: load_texture("search.png").await?.into(),
            order: load_texture("order.png").await?.into(),
            r#mod: load_texture("mod.png").await?.into(),
            star: load_texture("star.png").await?.into(),
            star_outline: load_texture("star_outline.png").await?.into(),
            plus: load_texture("plus.png").await?.into(),
            select: load_texture("select.png").await?.into(),
            export: load_texture("export.png").await?.into(),
        })
    }
}
