//! Ícones SVG compartilhados (estilo Lucide, traço branco para permitir tint).
//!
//! Cada ícone é um `&'static svg::Handle` criado uma única vez. Os widgets
//! consomem [`icon`], que aplica cor e tamanho de forma uniforme.

use iced::widget::svg;
use iced::{Color, Element, Length};
use std::sync::OnceLock;

macro_rules! def_icon {
    ($fn_name:ident, $svg_body:expr) => {
        pub fn $fn_name() -> &'static svg::Handle {
            static HANDLE: OnceLock<svg::Handle> = OnceLock::new();
            HANDLE.get_or_init(|| svg::Handle::from_memory($svg_body.as_bytes()))
        }
    };
}

def_icon!(
    rocket,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4.5 16.5c-1.5 1.26-2 5-2 5s3.74-.5 5-2c.71-.84.7-2.13-.09-2.91a2.18 2.18 0 0 0-2.91-.09z"/><path d="m12 15-3-3a22 22 0 0 1 2-3.95A12.88 12.88 0 0 1 22 2c0 2.72-.78 7.5-6 11a22.35 22.35 0 0 1-4 2z"/><path d="M9 12H4s.55-3.03 2-4c1.62-1.08 5 0 5 0"/><path d="M12 15v5s3.03-.55 4-2c1.08-1.62 0-5 0-5"/></svg>"#
);

def_icon!(
    search,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/></svg>"#
);

def_icon!(
    grid_apps,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="7" height="7" x="3" y="3" rx="1.8"/><rect width="7" height="7" x="14" y="3" rx="1.8"/><rect width="7" height="7" x="14" y="14" rx="1.8"/><rect width="7" height="7" x="3" y="14" rx="1.8"/></svg>"#
);

def_icon!(
    sliders,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="4" x2="10" y1="7" y2="7"/><line x1="14" x2="20" y1="7" y2="7"/><circle cx="12" cy="7" r="2.5"/><line x1="4" x2="14" y1="17" y2="17"/><line x1="18" x2="20" y1="17" y2="17"/><circle cx="16" cy="17" r="2.5"/></svg>"#
);

def_icon!(
    workspaces,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="14" x="3" y="5" rx="2.5"/><path d="M9 5v14"/><path d="M15 11h6"/></svg>"#
);

def_icon!(
    volume_high,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><path d="M15.54 8.46a5 5 0 0 1 0 7.07"/><path d="M19.07 4.93a10 10 0 0 1 0 14.14"/></svg>"#
);

def_icon!(
    volume_low,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><path d="M15.54 8.46a5 5 0 0 1 0 7.07"/></svg>"#
);

def_icon!(
    volume_mute,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><line x1="22" x2="16" y1="9" y2="15"/><line x1="16" x2="22" y1="9" y2="15"/></svg>"#
);

def_icon!(
    wifi,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 20h.01"/><path d="M2 8.82a15 15 0 0 1 20 0"/><path d="M5 12.859a10 10 0 0 1 14 0"/><path d="M8.5 16.429a5 5 0 0 1 7 0"/></svg>"#
);

def_icon!(
    wifi_off,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 20h.01"/><path d="M8.5 16.429a5 5 0 0 1 7 0"/><path d="M5 12.859a10 10 0 0 1 5.17-2.69"/><path d="M19 12.859a10 10 0 0 0-2.007-1.523"/><path d="M2 8.82a15 15 0 0 1 4.177-2.643"/><path d="M22 8.82a15 15 0 0 0-11.288-3.764"/><path d="m2 2 20 20"/></svg>"#
);

def_icon!(
    battery,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="16" height="10" x="2" y="7" rx="2" ry="2"/><line x1="22" x2="22" y1="11" y2="13"/><line x1="6" x2="12" y1="12" y2="12"/></svg>"#
);

def_icon!(
    battery_charging,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="16" height="10" x="2" y="7" rx="2" ry="2"/><line x1="22" x2="22" y1="11" y2="13"/><path d="m11 8-2 4h4l-2 4"/></svg>"#
);

def_icon!(
    chevron_down,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m6 9 6 6 6-6"/></svg>"#
);

def_icon!(
    chevron_left,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m15 18-6-6 6-6"/></svg>"#
);

def_icon!(
    chevron_right,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m9 18 6-6-6-6"/></svg>"#
);

def_icon!(
    power,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2v10"/><path d="M18.4 6.6a9 9 0 1 1-12.77.04"/></svg>"#
);

def_icon!(
    pin,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/></svg>"#
);

def_icon!(
    x,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg>"#
);

// Glifos dos controles de janela no mesmo desenho dos botões do Pila
// (`rpila/src/decoration.rs`): traço fino, viewBox 12×12, desenhados no hover
// dentro das "bolinhas" coloridas.

def_icon!(
    window_minimize,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="white" stroke-width="1.3" stroke-linecap="round"><path d="M3 6h6"/></svg>"#
);

def_icon!(
    window_maximize,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="white" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round"><path d="M6.6 3.4h2v2"/><path d="m6.7 5.3 1.9-1.9"/><path d="M5.4 8.6h-2v-2"/><path d="m5.3 6.7-1.9 1.9"/></svg>"#
);

def_icon!(
    window_close,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="white" stroke-width="1.3" stroke-linecap="round"><path d="m3.2 3.2 5.6 5.6"/><path d="M8.8 3.2 3.2 8.8"/></svg>"#
);

def_icon!(
    plus,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14"/><path d="M12 5v14"/></svg>"#
);

def_icon!(
    save,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15.2 3a2 2 0 0 1 1.4.6l3.8 3.8a2 2 0 0 1 .6 1.4V19a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z"/><path d="M17 21v-7a1 1 0 0 0-1-1H8a1 1 0 0 0-1 1v7"/><path d="M7 3v4a1 1 0 0 0 1 1h7"/></svg>"#
);

// Pastas em duas camadas (aba/traseira translúcida + frente sólida), no mesmo
// estilo preenchido dos arquivos. O tint do iced preserva o alfa, então a
// opacidade cria o contraste duotone sem precisar de cores fixas.
def_icon!(
    folder,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="white"><path fill-opacity=".5" d="M2.5 7.5A2.5 2.5 0 0 1 5 5h4.1c.66 0 1.28.3 1.7.82l1.02 1.26c.33.4.82.64 1.34.64H19a2.5 2.5 0 0 1 2.5 2.5v6.78A2.5 2.5 0 0 1 19 19.5H5A2.5 2.5 0 0 1 2.5 17z"/><path d="M2.5 11.25a2 2 0 0 1 2-2h15a2 2 0 0 1 2 2v5.5A2.75 2.75 0 0 1 18.75 19.5H5a2.5 2.5 0 0 1-2.5-2.5z"/></svg>"#
);

def_icon!(
    terminal,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="4 17 10 11 4 5"/><line x1="12" x2="20" y1="19" y2="19"/></svg>"#
);

def_icon!(
    settings,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/></svg>"#
);

def_icon!(
    clock,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/></svg>"#
);

def_icon!(
    sun,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4"/><path d="M12 2v2"/><path d="M12 20v2"/><path d="m4.93 4.93 1.41 1.41"/><path d="m17.66 17.66 1.41 1.41"/><path d="M2 12h2"/><path d="M20 12h2"/><path d="m6.34 17.66-1.41 1.41"/><path d="m19.07 4.93-1.41 1.41"/></svg>"#
);

def_icon!(
    moon,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/></svg>"#
);

def_icon!(
    hibernate,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2 20v-8a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v8"/><path d="M4 10V6a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v4"/><path d="M12 4v6"/><path d="M2 18h20"/></svg>"#
);

def_icon!(
    rotate_cw,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/></svg>"#
);

def_icon!(
    spinner,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2.6" stroke-linecap="round"><circle cx="12" cy="12" r="9" opacity="0.22"/><path d="M21 12a9 9 0 0 0-9-9"/></svg>"#
);

def_icon!(
    check,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5"/></svg>"#
);

def_icon!(
    lock,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/></svg>"#
);

def_icon!(
    monitor,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="20" height="14" x="2" y="3" rx="2"/><line x1="8" x2="16" y1="21" y2="21"/><line x1="12" x2="12" y1="17" y2="21"/></svg>"#
);

def_icon!(
    home,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 21v-8a1 1 0 0 0-1-1h-4a1 1 0 0 0-1 1v8"/><path d="M3 10a2 2 0 0 1 .709-1.528l7-5.999a2 2 0 0 1 2.582 0l7 5.999A2 2 0 0 1 21 10v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/></svg>"#
);

def_icon!(
    download,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" x2="12" y1="15" y2="3"/></svg>"#
);

def_icon!(
    image,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="18" x="3" y="3" rx="3"/><circle cx="8.5" cy="8.5" r="1.6"/><path d="m20.5 14.5-3.2-3.2a2 2 0 0 0-2.8 0L5.5 20.5"/></svg>"#
);

def_icon!(
    music,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18V5l11-2v12"/><circle cx="6.5" cy="18" r="2.5"/><circle cx="17.5" cy="15" r="2.5"/></svg>"#
);

def_icon!(
    video,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="m16 12.5 5-3v7l-5-3z"/><rect x="2.5" y="5.5" width="13.5" height="13" rx="3"/></svg>"#
);

// Conjunto de arquivos: página preenchida com canto dobrado em duotone e
// símbolo vazado por máscara (o tint do iced preserva o alfa, então o vazado
// fica transparente sobre qualquer fundo). Todos usam a mesma silhueta 24×24.
def_icon!(
    file,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="white"><path d="M6.5 3h7.4v3.8A2 2 0 0 0 15.9 8.8H20V19a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 19V5.5A2.5 2.5 0 0 1 6.5 3z"/><path fill-opacity=".45" d="M13.9 3L20 8.8h-4.1a2 2 0 0 1-2-2z"/></svg>"#
);

def_icon!(
    file_text,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="white"><defs><mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="24" height="24"><rect width="24" height="24" fill="white"/><g fill="none" stroke="black" stroke-width="1.55" stroke-linecap="round"><path d="M8.4 12.6h7.2M8.4 15.6h7.2M8.4 18.6h4.4"/></g></mask></defs><path mask="url(#m)" d="M6.5 3h7.4v3.8A2 2 0 0 0 15.9 8.8H20V19a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 19V5.5A2.5 2.5 0 0 1 6.5 3z"/><path fill-opacity=".45" d="M13.9 3L20 8.8h-4.1a2 2 0 0 1-2-2z"/></svg>"#
);

def_icon!(
    file_code,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="white"><defs><mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="24" height="24"><rect width="24" height="24" fill="white"/><g fill="none" stroke="black" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"><path d="m10 12.9-2.5 2.5 2.5 2.5M14 12.9l2.5 2.5-2.5 2.5"/></g></mask></defs><path mask="url(#m)" d="M6.5 3h7.4v3.8A2 2 0 0 0 15.9 8.8H20V19a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 19V5.5A2.5 2.5 0 0 1 6.5 3z"/><path fill-opacity=".45" d="M13.9 3L20 8.8h-4.1a2 2 0 0 1-2-2z"/></svg>"#
);

def_icon!(
    file_pdf,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="white"><defs><mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="24" height="24"><rect width="24" height="24" fill="white"/><g fill="none" stroke="black" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M8 18.6v-5.5h1.25a1.35 1.35 0 0 1 0 2.7H8M12.1 18.6v-5.5h.9a1.45 1.45 0 0 1 1.45 1.45v2.6a1.45 1.45 0 0 1-1.45 1.45zM17.7 13.1h-1.9v5.5M15.8 15.8h1.6"/></g></mask></defs><path mask="url(#m)" d="M6.5 3h7.4v3.8A2 2 0 0 0 15.9 8.8H20V19a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 19V5.5A2.5 2.5 0 0 1 6.5 3z"/><path fill-opacity=".45" d="M13.9 3L20 8.8h-4.1a2 2 0 0 1-2-2z"/></svg>"#
);

def_icon!(
    file_image,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="white"><defs><mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="24" height="24"><rect width="24" height="24" fill="white"/><circle cx="9.6" cy="13.5" r="1.25" fill="black"/><path d="m7.8 18.8 2.6-2.6 1.7 1.7 1.5-1.4 2.2 2.3z" fill="black" stroke="black" stroke-width=".6" stroke-linejoin="round"/></mask></defs><path mask="url(#m)" d="M6.5 3h7.4v3.8A2 2 0 0 0 15.9 8.8H20V19a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 19V5.5A2.5 2.5 0 0 1 6.5 3z"/><path fill-opacity=".45" d="M13.9 3L20 8.8h-4.1a2 2 0 0 1-2-2z"/></svg>"#
);

def_icon!(
    file_video,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="white"><defs><mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="24" height="24"><rect width="24" height="24" fill="white"/><path d="m10.2 12.7 4.8 2.5-4.8 2.5z" fill="black" stroke="black" stroke-width=".8" stroke-linejoin="round"/></mask></defs><path mask="url(#m)" d="M6.5 3h7.4v3.8A2 2 0 0 0 15.9 8.8H20V19a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 19V5.5A2.5 2.5 0 0 1 6.5 3z"/><path fill-opacity=".45" d="M13.9 3L20 8.8h-4.1a2 2 0 0 1-2-2z"/></svg>"#
);

def_icon!(
    file_audio,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="white"><defs><mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="24" height="24"><rect width="24" height="24" fill="white"/><g fill="black" stroke="black" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"><path d="M10.1 18.1v-4.9l5.3-1.1v4.7" fill="none"/><ellipse cx="8.7" cy="18.1" rx="1.45" ry="1.1" stroke="none"/><ellipse cx="14" cy="17" rx="1.45" ry="1.1" stroke="none"/></g></mask></defs><path mask="url(#m)" d="M6.5 3h7.4v3.8A2 2 0 0 0 15.9 8.8H20V19a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 19V5.5A2.5 2.5 0 0 1 6.5 3z"/><path fill-opacity=".45" d="M13.9 3L20 8.8h-4.1a2 2 0 0 1-2-2z"/></svg>"#
);

def_icon!(
    file_archive,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="white"><defs><mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="24" height="24"><rect width="24" height="24" fill="white"/><g fill="none" stroke="black" stroke-width="1.35" stroke-linejoin="round"><rect x="10.2" y="11.4" width="3.6" height="8.2" rx="1.2"/><path d="M10.2 13.7h3.6M10.2 16h3.6M10.2 18.3h3.6" stroke-width="1.2"/></g></mask></defs><path mask="url(#m)" d="M6.5 3h7.4v3.8A2 2 0 0 0 15.9 8.8H20V19a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 19V5.5A2.5 2.5 0 0 1 6.5 3z"/><path fill-opacity=".45" d="M13.9 3L20 8.8h-4.1a2 2 0 0 1-2-2z"/></svg>"#
);

def_icon!(
    file_sheet,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="white"><defs><mask id="m" maskUnits="userSpaceOnUse" x="0" y="0" width="24" height="24"><rect width="24" height="24" fill="white"/><g fill="none" stroke="black" stroke-width="1.35" stroke-linejoin="round"><rect x="8.3" y="12.2" width="7.8" height="7" rx="1.2"/><path d="M8.3 15.7h7.8M12.2 12.2v7"/></g></mask></defs><path mask="url(#m)" d="M6.5 3h7.4v3.8A2 2 0 0 0 15.9 8.8H20V19a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 19V5.5A2.5 2.5 0 0 1 6.5 3z"/><path fill-opacity=".45" d="M13.9 3L20 8.8h-4.1a2 2 0 0 1-2-2z"/></svg>"#
);

def_icon!(
    archive,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect width="19" height="5" x="2.5" y="3.5" rx="1.5"/><path d="M4.5 8.5v10A2.5 2.5 0 0 0 7 21h10a2.5 2.5 0 0 0 2.5-2.5v-10"/><path d="M10 12.5h4"/></svg>"#
);

def_icon!(
    folder_open,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="white"><path fill-opacity=".5" d="M2.5 7.5A2.5 2.5 0 0 1 5 5h4.1c.66 0 1.28.3 1.7.82l1.02 1.26c.33.4.82.64 1.34.64H19a2.5 2.5 0 0 1 2.5 2.5v2.3h-19z"/><path d="M18.2 10.5a1.35 1.35 0 0 1 1.31 1.68l-1.56 6.33a2 2 0 0 1-1.94 1.49H2.8a1.45 1.45 0 0 1-1.41-1.85l1.57-6.35a2.2 2.2 0 0 1 2.13-1.3z"/></svg>"#
);

def_icon!(
    folder_plus,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="white"><path fill-opacity=".5" d="M2.5 7.5A2.5 2.5 0 0 1 5 5h4.1c.66 0 1.28.3 1.7.82l1.02 1.26c.33.4.82.64 1.34.64H19a2.5 2.5 0 0 1 2.5 2.5v6.78A2.5 2.5 0 0 1 19 19.5H5A2.5 2.5 0 0 1 2.5 17z"/><path fill-rule="evenodd" d="M2.5 11.25a2 2 0 0 1 2-2h15a2 2 0 0 1 2 2v5.5A2.75 2.75 0 0 1 18.75 19.5H5a2.5 2.5 0 0 1-2.5-2.5zM11.1 11.6a.9.9 0 0 1 .9.9v1.6h1.6a.9.9 0 0 1 0 1.8H12v1.6a.9.9 0 0 1-1.8 0v-1.6H8.6a.9.9 0 0 1 0-1.8h1.6v-1.6a.9.9 0 0 1 .9-.9z"/></svg>"#
);

def_icon!(
    filter,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3.5 5h17l-6.6 7.8v5.1L10.1 20v-7.2z"/></svg>"#
);

def_icon!(
    menu,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7h16"/><path d="M4 12h16"/><path d="M4 17h16"/></svg>"#
);

def_icon!(
    sort,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M8 4v16"/><path d="m5 7 3-3 3 3"/><path d="M16 20V4"/><path d="m13 17 3 3 3-3"/></svg>"#
);

def_icon!(
    arrow_up,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m5 12 7-7 7 7"/><path d="M12 19V5"/></svg>"#
);

def_icon!(
    list,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="8" x2="21" y1="6" y2="6"/><line x1="8" x2="21" y1="12" y2="12"/><line x1="8" x2="21" y1="18" y2="18"/><line x1="3" x2="3.01" y1="6" y2="6"/><line x1="3" x2="3.01" y1="12" y2="12"/><line x1="3" x2="3.01" y1="18" y2="18"/></svg>"#
);

def_icon!(
    eye,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0"/><circle cx="12" cy="12" r="3"/></svg>"#
);

def_icon!(
    eye_off,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10.733 5.076a10.744 10.744 0 0 1 11.205 6.575 1 1 0 0 1 0 .696 10.747 10.747 0 0 1-1.444 2.49"/><path d="M14.084 14.158a3 3 0 0 1-4.242-4.242"/><path d="M17.479 17.499a10.75 10.75 0 0 1-15.417-5.151 1 1 0 0 1 0-.696 10.75 10.75 0 0 1 4.446-5.143"/><path d="m2 2 20 20"/></svg>"#
);

def_icon!(
    copy,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/></svg>"#
);

def_icon!(
    scissors,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="6" cy="6" r="3"/><path d="M8.12 8.12 12 12"/><path d="M20 4 8.12 15.88"/><circle cx="6" cy="18" r="3"/><path d="M14.8 14.8 20 20"/></svg>"#
);

def_icon!(
    clipboard,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="8" height="4" x="8" y="2" rx="1" ry="1"/><path d="M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2"/></svg>"#
);

def_icon!(
    trash,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/><line x1="10" x2="10" y1="11" y2="17"/><line x1="14" x2="14" y1="11" y2="17"/></svg>"#
);

def_icon!(
    pencil,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/><path d="m15 5 4 4"/></svg>"#
);

def_icon!(
    hard_drive,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="22" x2="2" y1="12" y2="12"/><path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/><line x1="6" x2="6.01" y1="16" y2="16"/><line x1="10" x2="10.01" y1="16" y2="16"/></svg>"#
);

// Servidor/rack: usado para discos virtuais SSH/SFTP e conexões remotas.
def_icon!(
    server,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="7" x="3" y="3" rx="2"/><rect width="18" height="7" x="3" y="14" rx="2"/><path d="M7 6.5h.01"/><path d="M7 17.5h.01"/><path d="M11 6.5h6"/><path d="M11 17.5h6"/></svg>"#
);

def_icon!(
    usb,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="10" cy="7" r="1"/><circle cx="4" cy="20" r="1"/><circle cx="10" cy="20" r="1"/><circle cx="16" cy="20" r="1"/><path d="M12 2v4"/><path d="m8 10 4-4 4 4"/><path d="M10 20v-4a2 2 0 0 1 2-2 2 2 0 0 1 2 2v4"/><path d="M4 20v-6a2 2 0 0 1 2-2h8"/></svg>"#
);

def_icon!(
    eject,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14"/><path d="m12 5 7 7H5z"/><line x1="5" x2="19" y1="19" y2="19"/></svg>"#
);

def_icon!(
    eraser,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m7 21-4.3-4.3c-1-1-1-2.5 0-3.4l9.6-9.6c1-1 2.5-1 3.4 0l5.6 5.6c1 1 1 2.5 0 3.4L13 21"/><path d="M22 21H7"/><path d="m5 11 9 9"/></svg>"#
);

def_icon!(
    mic,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3Z"/><path d="M19 10v2a7 7 0 0 1-14 0v-2"/><line x1="12" x2="12" y1="19" y2="22"/></svg>"#
);

def_icon!(
    mouse_pointer_click,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 9l5 12 1.8-5.2L21 14Z"/><path d="M7.2 2.2 8 5.1"/><path d="m5.1 8-2.9-.8"/><path d="M14 4.1 12 6"/><path d="m6 12-1.9 2"/></svg>"#
);

def_icon!(
    package,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m7.5 4.27 9 5.15"/><path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z"/><path d="m3.3 7 8.7 5 8.7-5"/><path d="M12 22V12"/></svg>"#
);

def_icon!(
    bluetooth,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m7 7 10 10-5 5V2l5 5L7 17"/></svg>"#
);

def_icon!(
    user,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2"/><circle cx="12" cy="7" r="4"/></svg>"#
);

def_icon!(
    activity,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M22 12h-2.48a2 2 0 0 0-1.93 1.46l-2.35 8.36a.25.25 0 0 1-.48 0L9.24 2.18a.25.25 0 0 0-.48 0l-2.35 8.36A2 2 0 0 1 4.49 12H2"/></svg>"#
);

def_icon!(
    cpu,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect width="16" height="16" x="4" y="4" rx="2"/><rect width="6" height="6" x="9" y="9" rx="1"/><path d="M15 2v2"/><path d="M15 20v2"/><path d="M2 15h2"/><path d="M2 9h2"/><path d="M20 15h2"/><path d="M20 9h2"/><path d="M9 2v2"/><path d="M9 20v2"/></svg>"#
);

def_icon!(
    play,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="6 3 20 12 6 21 6 3"/></svg>"#
);

def_icon!(
    pause,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="14" y="4" width="4" height="16" rx="1"/><rect x="6" y="4" width="4" height="16" rx="1"/></svg>"#
);

def_icon!(
    refresh,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/><path d="M8 16H3v5"/></svg>"#
);

def_icon!(
    info,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/></svg>"#
);

def_icon!(
    warning,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><path d="M12 9v4"/><path d="M12 17h.01"/></svg>"#
);

def_icon!(
    shield,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"/></svg>"#
);

def_icon!(
    stop,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><rect width="6" height="6" x="9" y="9" rx="1"/></svg>"#
);

def_icon!(
    restart,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/></svg>"#
);

/// Renderiza um ícone com cor e tamanho.
pub fn icon<'a, Message: 'a>(handle: svg::Handle, size: f32, color: Color) -> Element<'a, Message> {
    svg(handle)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_, _| svg::Style { color: Some(color) })
        .into()
}

/// Como [`icon`], mas com rotação em radianos (usado em spinners).
pub fn icon_rotated<'a, Message: 'a>(
    handle: svg::Handle,
    size: f32,
    color: Color,
    radians: f32,
) -> Element<'a, Message> {
    svg(handle)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .rotation(radians)
        .style(move |_, _| svg::Style { color: Some(color) })
        .into()
}

/// Renderiza um ícone sem tint, preservando as cores originais do SVG
/// (necessário para ícones de aplicativos do tema do sistema).
pub fn icon_original<'a, Message: 'a>(handle: svg::Handle, size: f32) -> Element<'a, Message> {
    svg(handle)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}

/// Retorna o ícone mais adequado para um ID/nome de aplicativo.
pub fn app_fallback_icon(app_id: &str) -> svg::Handle {
    let id = app_id.to_lowercase();
    if id.contains("term") || id.contains("console") || id.contains("foot") {
        terminal().clone()
    } else if id.contains("file") || id.contains("folder") || id.contains("nautilus") {
        folder().clone()
    } else if id.contains("setting") || id.contains("control") {
        settings().clone()
    } else {
        grid_apps().clone()
    }
}

/// Ícone já resolvido para um aplicativo.
#[derive(Clone, Debug)]
pub enum AppIcon {
    Svg(svg::Handle),
    Image(iced::widget::image::Handle),
    Fallback(svg::Handle),
}

/// Resolve (e cacheia) o ícone real de um `.desktop` usando o tema de ícones
/// do sistema (`freedesktop-icons`). Se nada for encontrado, usa o fallback
/// desenhado à mão.
pub fn resolve_app_icon(icon_name: &str, app_id: &str, size: u16) -> AppIcon {
    use std::collections::HashMap;
    use std::sync::Mutex;

    // Bucket por tamanho; dentro dele comparamos o nome sem alocar uma chave
    // nova a cada frame (a dock/launcher resolvem o mesmo ícone toda hora).
    type IconCache = HashMap<u16, Vec<(String, AppIcon)>>;
    static CACHE: OnceLock<Mutex<IconCache>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let name = if icon_name.trim().is_empty() {
        app_id
    } else {
        icon_name.trim()
    };

    if let Ok(cache) = cache.lock()
        && let Some(entries) = cache.get(&size)
        && let Some((_, icon)) = entries.iter().find(|(cached, _)| cached == name)
    {
        return icon.clone();
    }

    let path = std::path::Path::new(name)
        .is_absolute()
        .then(|| std::path::PathBuf::from(name))
        .filter(|path| path.is_file())
        .or_else(|| {
            freedesktop_icons::lookup(name)
                .with_size(size)
                .with_scale(1)
                .with_cache()
                .find()
        });

    let icon = match path {
        Some(path) => match path.extension().and_then(|ext| ext.to_str()) {
            Some("svg") => AppIcon::Svg(svg::Handle::from_path(path)),
            Some("png" | "jpg" | "jpeg" | "webp") => {
                AppIcon::Image(iced::widget::image::Handle::from_path(path))
            }
            _ => AppIcon::Fallback(app_fallback_icon(app_id)),
        },
        None => AppIcon::Fallback(app_fallback_icon(app_id)),
    };

    if let Ok(mut cache) = cache.lock() {
        cache
            .entry(size)
            .or_default()
            .push((name.to_string(), icon.clone()));
    }
    icon
}
