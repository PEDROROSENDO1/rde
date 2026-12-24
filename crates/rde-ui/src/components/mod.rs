//! Componentes visuais compartilhados pelo shell e pelos apps.
//!
//! A API pública é reexportada aqui; os widgets ficam agrupados por
//! responsabilidade nos submodules:
//! - [`controls`]: textos, botões, pílulas, sliders, cartões e divisores;
//! - [`app_tile`]: tiles e ícones de aplicativos;
//! - [`menu`]: itens/divisores de menu e cabeçalhos de popover;
//! - [`sidebar`]: barra lateral padrão dos aplicativos;
//! - [`header_bar`]: barra de título CSD (título + controles de janela).

mod app_tile;
mod controls;
mod header_bar;
mod menu;
mod sidebar;
mod tabs;

pub use app_tile::*;
pub use controls::*;
pub use header_bar::*;
pub use menu::*;
pub use sidebar::*;
pub use tabs::*;
