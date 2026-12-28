//! Renderização em software da tela de bloqueio (`tiny-skia` + `cosmic-text`).
//!
//! O layout reaproveita o design da tela de login (`rde-greeter`): fundo
//! configurado com escurecimento, relógio grande, avatar circular com inicial,
//! nome, campo de senha em pílula, botão accent e texto de status abaixo.
//!
//! Para desempenho máximo em uma tela essencialmente estática:
//! - o fundo já com o escurecimento é composto uma única vez por saída/ escala;
//! - os textos são moldados e rasterizados uma vez e ficam em cache de pequenos
//!   pixmaps (o `SwashCache` também é reaproveitado entre desenhos);
//! - cada alteração de estado (digitação, hover, relógio, status) redesenha
//!   apenas o retângulo sujo correspondente, direto no buffer `wl_shm` quando o
//!   compositor oferece formato RGBA (`Abgr8888`), sem cópia nem troca de canais
//!   da tela inteira.

use chrono::{DateTime, Datelike, Local, Timelike, Weekday};
use cosmic_text::{
    Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Weight,
};
use rde_core::ThemeTokens;
use std::path::Path;
use tiny_skia::{
    Color, FillRule, IntSize, Paint, PathBuilder, Pixmap, PixmapMut, PixmapPaint, Rect, Shader,
    Stroke, Transform,
};

const FONT_REGULAR: &[u8] =
    include_bytes!("../../../crates/rde-ui/assets/fonts/Inter-Regular.ttf");
const FONT_SEMIBOLD: &[u8] =
    include_bytes!("../../../crates/rde-ui/assets/fonts/Inter-SemiBold.ttf");
const GEIST_REGULAR: &[u8] =
    include_bytes!("../../../crates/rde-ui/assets/fonts/Geist-Regular.ttf");
const GEIST_SEMIBOLD: &[u8] =
    include_bytes!("../../../crates/rde-ui/assets/fonts/Geist-SemiBold.ttf");

const CLOCK_SIZE: f32 = 64.0;
const DATE_SIZE: f32 = 15.0;
const AVATAR_SIZE: f32 = 72.0;
const NAME_SIZE: f32 = 17.0;
const INPUT_WIDTH: f32 = 280.0;
const CONTROL_HEIGHT: f32 = 28.0;
const BUTTON_WIDTH: f32 = 148.0;
const BUTTON_HEIGHT: f32 = 28.0;
const STATUS_SIZE: f32 = 12.5;
const GAP: f32 = 12.0;
const CLOCK_GAP: f32 = 24.0;
const MAX_CACHED_TEXTS: usize = 96;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl RectF {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.width && py >= self.y && py <= self.y + self.height
    }
}

/// Geometria lógica (independente da escala do output) usada tanto para
/// desenhar quanto para testar cliques no botão.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub clock_y: Option<f32>,
    pub date_y: Option<f32>,
    pub avatar_center: (f32, f32),
    pub name_y: f32,
    pub input: RectF,
    pub button: RectF,
    pub status_y: f32,
}

pub fn layout(model: &RenderModel, width: f32, height: f32) -> Layout {
    let cx = width * 0.5;
    let main_height =
        AVATAR_SIZE + GAP + 22.0 + GAP + 4.0 + CONTROL_HEIGHT + GAP + BUTTON_HEIGHT + GAP + 17.0;
    let clock_block = if model.show_clock {
        (CLOCK_SIZE + 6.0) + 24.0 + CLOCK_GAP
    } else {
        0.0
    };
    let total = clock_block + main_height;
    let top = ((height - total) * 0.5).max(16.0);

    let (clock_y, date_y, main_top) = if model.show_clock {
        (Some(top), Some(top + CLOCK_SIZE + 6.0), top + clock_block)
    } else {
        (None, None, top)
    };

    let avatar_top = main_top;
    let avatar_center = (cx, avatar_top + AVATAR_SIZE * 0.5);
    let name_y = avatar_top + AVATAR_SIZE + GAP;
    let input_y = name_y + 22.0 + GAP + 4.0;
    let input = RectF {
        x: cx - INPUT_WIDTH * 0.5,
        y: input_y,
        width: INPUT_WIDTH,
        height: CONTROL_HEIGHT,
    };
    let button_y = input_y + CONTROL_HEIGHT + GAP;
    let button = RectF {
        x: cx - BUTTON_WIDTH * 0.5,
        y: button_y,
        width: BUTTON_WIDTH,
        height: BUTTON_HEIGHT,
    };
    let status_y = button_y + BUTTON_HEIGHT + GAP;
    Layout {
        clock_y,
        date_y,
        avatar_center,
        name_y,
        input,
        button,
        status_y,
    }
}

#[derive(Debug, Clone)]
pub struct RenderModel {
    pub username: String,
    pub display_name: String,
    pub password_len: usize,
    pub authenticating: bool,
    pub status: Option<String>,
    pub status_is_error: bool,
    pub hover_button: bool,
    pub time: String,
    pub date: String,
    pub show_clock: bool,
    pub input_radius: f32,
    pub has_background: bool,
    pub family: &'static str,
}

/// Regiões que mudaram desde o último desenho.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Dirty(u8);

impl Dirty {
    pub const CLOCK: Self = Self(1 << 0);
    pub const INPUT: Self = Self(1 << 1);
    pub const BUTTON: Self = Self(1 << 2);
    pub const STATUS: Self = Self(1 << 3);
    pub const FULL: Self = Self(1 << 7);

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn is_full(self) -> bool {
        self.0 & Self::FULL.0 != 0
    }
}

/// Retângulo em pixels físicos do buffer (`x1`/`y1` exclusivos).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RectPx {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl RectPx {
    pub fn full(width: u32, height: u32) -> Self {
        Self {
            x0: 0,
            y0: 0,
            x1: width as i32,
            y1: height as i32,
        }
    }

    fn clipped(x0: f32, y0: f32, x1: f32, y1: f32, width: u32, height: u32) -> Self {
        let max_x = width as i32;
        let max_y = height as i32;
        Self {
            x0: (x0.floor() as i32).clamp(0, max_x),
            y0: (y0.floor() as i32).clamp(0, max_y),
            x1: (x1.ceil() as i32).clamp(0, max_x),
            y1: (y1.ceil() as i32).clamp(0, max_y),
        }
    }

    pub fn width(self) -> i32 {
        (self.x1 - self.x0).max(0)
    }

    pub fn height(self) -> i32 {
        (self.y1 - self.y0).max(0)
    }

    pub fn is_empty(self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    fn intersects(self, other: &Self) -> bool {
        self.x0 < other.x1 && other.x0 < self.x1 && self.y0 < other.y1 && other.y0 < self.y1
    }

    fn union(self, other: &Self) -> Self {
        Self {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }
}

struct ElementBoxes {
    clock: Option<RectPx>,
    avatar: RectPx,
    name: RectPx,
    input: RectPx,
    button: RectPx,
    status: RectPx,
}

fn logical_rect(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    scale: f32,
    phys_width: u32,
    phys_height: u32,
) -> RectPx {
    RectPx::clipped(
        x * scale,
        y * scale,
        (x + width) * scale,
        (y + height) * scale,
        phys_width,
        phys_height,
    )
}

fn element_boxes(
    geo: &Layout,
    model: &RenderModel,
    phys_width: u32,
    phys_height: u32,
    scale: f32,
) -> ElementBoxes {
    let logical_width = phys_width as f32 / scale;
    let clock = if model.show_clock {
        match (geo.clock_y, geo.date_y) {
            (Some(clock_y), Some(date_y)) => {
                // Faixa central suficiente para o relógio e a data mais longa
                // em português; bem menor que a largura total em telas grandes.
                let half = 300.0_f32.min(logical_width * 0.5);
                let cx = geo.avatar_center.0;
                Some(logical_rect(
                    cx - half,
                    clock_y - 8.0,
                    half * 2.0,
                    (date_y + DATE_SIZE * 1.25 + 8.0) - (clock_y - 8.0),
                    scale,
                    phys_width,
                    phys_height,
                ))
            }
            _ => None,
        }
    } else {
        None
    };

    let (avatar_cx, avatar_cy) = geo.avatar_center;
    let avatar_half = AVATAR_SIZE * 0.5 + 6.0;
    let avatar = logical_rect(
        avatar_cx - avatar_half,
        avatar_cy - avatar_half,
        avatar_half * 2.0,
        avatar_half * 2.0,
        scale,
        phys_width,
        phys_height,
    );
    let name = logical_rect(
        0.0,
        geo.name_y - 4.0,
        logical_width,
        NAME_SIZE * 1.25 + 8.0,
        scale,
        phys_width,
        phys_height,
    );
    let input = logical_rect(
        geo.input.x - 4.0,
        geo.input.y - 4.0,
        geo.input.width + 8.0,
        geo.input.height + 8.0,
        scale,
        phys_width,
        phys_height,
    );
    let button = logical_rect(
        geo.button.x - 4.0,
        geo.button.y - 4.0,
        geo.button.width + 8.0,
        geo.button.height + 8.0,
        scale,
        phys_width,
        phys_height,
    );
    let status = logical_rect(
        0.0,
        geo.status_y - 4.0,
        logical_width,
        STATUS_SIZE * 1.25 + 8.0,
        scale,
        phys_width,
        phys_height,
    );

    ElementBoxes {
        clock,
        avatar,
        name,
        input,
        button,
        status,
    }
}

/// Resolve o retângulo físico a redesenhar. Expande a união inicial até
/// conter por inteiro qualquer elemento que a toque, evitando compor texto ou
/// formas duas vezes sobre pixels já desenhados.
fn resolve_dirty(
    boxes: &ElementBoxes,
    dirty: Dirty,
    width: u32,
    height: u32,
) -> Option<RectPx> {
    if dirty.is_empty() {
        return None;
    }
    if dirty.is_full() {
        return Some(RectPx::full(width, height));
    }
    let mut rect: Option<RectPx> = None;
    let mut include = |candidate: Option<RectPx>| {
        if let Some(candidate) = candidate.filter(|candidate| !candidate.is_empty()) {
            rect = Some(match rect {
                Some(current) => current.union(&candidate),
                None => candidate,
            });
        }
    };
    if dirty.contains(Dirty::CLOCK) {
        include(boxes.clock);
    }
    if dirty.contains(Dirty::INPUT) {
        include(Some(boxes.input));
    }
    if dirty.contains(Dirty::BUTTON) {
        include(Some(boxes.button));
    }
    if dirty.contains(Dirty::STATUS) {
        include(Some(boxes.status));
    }
    let mut rect = rect?;

    loop {
        let mut next = rect;
        for candidate in [
            boxes.clock,
            Some(boxes.avatar),
            Some(boxes.name),
            Some(boxes.input),
            Some(boxes.button),
            Some(boxes.status),
        ]
        .into_iter()
        .flatten()
        {
            if !candidate.is_empty() && candidate.intersects(&next) {
                next = next.union(&candidate);
            }
        }
        if next == rect {
            break;
        }
        rect = next;
    }
    Some(rect)
}

pub fn font_system() -> FontSystem {
    let mut db = cosmic_text::fontdb::Database::new();
    db.load_font_data(FONT_REGULAR.to_vec());
    db.load_font_data(FONT_SEMIBOLD.to_vec());
    db.load_font_data(GEIST_REGULAR.to_vec());
    db.load_font_data(GEIST_SEMIBOLD.to_vec());
    FontSystem::new_with_locale_and_db("pt_BR.UTF-8".to_string(), db)
}

/// Nome da família empacotada correspondente ao preset do tema.
pub fn family_name(tokens: &ThemeTokens) -> &'static str {
    match tokens.typography.font {
        rde_core::FontPreset::Geist => "Geist",
        // Adwaita Sans não é empacotada; Inter serve de métrica aproximada.
        rde_core::FontPreset::Inter | rde_core::FontPreset::AdwaitaSans => "Inter",
    }
}

pub fn date_text_pt(now: DateTime<Local>) -> String {
    let weekday = match now.weekday() {
        Weekday::Mon => "Segunda-feira",
        Weekday::Tue => "Terça-feira",
        Weekday::Wed => "Quarta-feira",
        Weekday::Thu => "Quinta-feira",
        Weekday::Fri => "Sexta-feira",
        Weekday::Sat => "Sábado",
        Weekday::Sun => "Domingo",
    };
    let month = match now.month() {
        1 => "janeiro",
        2 => "fevereiro",
        3 => "março",
        4 => "abril",
        5 => "maio",
        6 => "junho",
        7 => "julho",
        8 => "agosto",
        9 => "setembro",
        10 => "outubro",
        11 => "novembro",
        _ => "dezembro",
    };
    format!("{weekday}, {} de {month}", now.day())
}

pub fn time_text(now: DateTime<Local>) -> String {
    format!("{:02}:{:02}", now.hour(), now.minute())
}

/// Carrega a imagem de fundo e a recorta/preenche no tamanho físico do output.
pub fn load_background(path: &Path, width: u32, height: u32) -> Option<Pixmap> {
    let image = image::open(path).ok()?.to_rgba8();
    let resized = image::DynamicImage::ImageRgba8(image)
        .resize_to_fill(
            width.max(1),
            height.max(1),
            image::imageops::FilterType::CatmullRom,
        )
        .to_rgba8();
    let mut data = resized.into_raw();
    // O Pixmap espera RGBA pré-multiplicado; imagens de fundo são opacas, mas
    // fazemos a multiplicação por segurança para PNGs com transparência.
    for pixel in data.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        pixel[0] = ((u16::from(pixel[0]) * alpha + 127) / 255) as u8;
        pixel[1] = ((u16::from(pixel[1]) * alpha + 127) / 255) as u8;
        pixel[2] = ((u16::from(pixel[2]) * alpha + 127) / 255) as u8;
    }
    Pixmap::from_vec(data, IntSize::from_wh(width.max(1), height.max(1))?)
}

/// Monta o fundo estático já com o escurecimento aplicado. É desenhado uma
/// única vez por tamanho/escala de saída.
pub fn build_base(
    tokens: &ThemeTokens,
    background_source: Option<&Path>,
    background_dim: f32,
    width: u32,
    height: u32,
) -> (Pixmap, bool) {
    let width = width.max(1);
    let height = height.max(1);
    if let Some(source) = background_source
        && let Some(mut background) = load_background(source, width, height)
    {
        if background_dim > 0.0 {
            let mut target = background.as_mut();
            fill_rect(
                &mut target,
                0.0,
                0.0,
                width as f32,
                height as f32,
                [
                    0,
                    0,
                    0,
                    (background_dim.clamp(0.0, 0.85) * 255.0).round() as u8,
                ],
                1.0,
            );
        }
        return (background, true);
    }

    let mut base =
        Pixmap::new(width, height).unwrap_or_else(|| Pixmap::new(1, 1).expect("pixmap 1x1"));
    {
        let mut target = base.as_mut();
        fill_rect(
            &mut target,
            0.0,
            0.0,
            width as f32,
            height as f32,
            tokens.surfaces.window_bg_rgba,
            1.0,
        );
    }
    (base, false)
}

#[derive(Debug, Clone, Copy)]
enum Align {
    #[allow(dead_code)]
    Left,
    Center,
    #[allow(dead_code)]
    Right,
}

struct CachedText {
    text: String,
    family: &'static str,
    physical_size: f32,
    weight: Weight,
    color: [u8; 4],
    scale: f32,
    pad: i32,
    logical_width: f32,
    pixmap: Pixmap,
}

impl CachedText {
    fn matches(
        &self,
        text: &str,
        family: &'static str,
        physical_size: f32,
        weight: Weight,
        color: [u8; 4],
        scale: f32,
    ) -> bool {
        self.physical_size.to_bits() == physical_size.to_bits()
            && self.scale.to_bits() == scale.to_bits()
            && self.weight == weight
            && self.color == color
            && self.family == family
            && self.text == text
    }
}

/// Estado persistente de rasterização: banco de fontes, contexto de glifos e
/// cache de textos já desenhados.
pub struct Renderer {
    font_system: FontSystem,
    swash: SwashCache,
    texts: Vec<CachedText>,
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            font_system: font_system(),
            swash: SwashCache::new(),
            texts: Vec::new(),
        }
    }

    fn cached_text_index(
        &mut self,
        text: &str,
        family: &'static str,
        physical_size: f32,
        weight: Weight,
        color: [u8; 4],
        scale: f32,
    ) -> usize {
        if let Some(index) = self.texts.iter().position(|cached| {
            cached.matches(text, family, physical_size, weight, color, scale)
        }) {
            return index;
        }
        if self.texts.len() >= MAX_CACHED_TEXTS {
            self.texts.clear();
        }
        let cached = self.rasterize_text(text, family, physical_size, weight, color, scale);
        self.texts.push(cached);
        self.texts.len() - 1
    }

    fn rasterize_text(
        &mut self,
        text: &str,
        family: &'static str,
        physical_size: f32,
        weight: Weight,
        color: [u8; 4],
        scale: f32,
    ) -> CachedText {
        let Renderer {
            font_system, swash, ..
        } = self;
        let line_height = physical_size * 1.25;
        let pad = (8.0 * scale).ceil() as i32;
        let mut buffer = Buffer::new(font_system, Metrics::new(physical_size, line_height));
        buffer.set_size(font_system, Some(1_000_000.0), None);
        let attrs = Attrs::new().family(Family::Name(family)).weight(weight);
        buffer.set_text(font_system, text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(font_system, false);

        let max_width = buffer
            .layout_runs()
            .map(|run| run.line_w)
            .fold(0.0_f32, f32::max);
        let pixmap_width = (max_width.ceil() as i32 + pad * 2).max(1) as u32;
        let pixmap_height = (line_height.ceil() as i32 + pad * 2).max(1) as u32;
        let mut pixmap = Pixmap::new(pixmap_width, pixmap_height)
            .unwrap_or_else(|| Pixmap::new(1, 1).expect("pixmap 1x1"));

        for run in buffer.layout_runs() {
            let line_offset = run.line_y.round() as i32;
            for glyph in run.glyphs {
                let physical = glyph.physical((pad as f32, pad as f32), 1.0);
                let Some(image) = swash.get_image_uncached(font_system, physical.cache_key)
                else {
                    continue;
                };
                let width = image.placement.width;
                let height = image.placement.height;
                if width == 0 || height == 0 {
                    continue;
                }
                let glyph_color = glyph
                    .color_opt
                    .map(|color| {
                        let [r, g, b, a] = color.as_rgba();
                        [r, g, b, a]
                    })
                    .unwrap_or(color);
                let mut data = vec![0u8; width as usize * height as usize * 4];
                match image.content {
                    SwashContent::Mask => {
                        for (index, &coverage) in image.data.iter().enumerate() {
                            let alpha = u16::from(coverage);
                            let r = (u16::from(glyph_color[0]) * alpha + 127) / 255;
                            let g = (u16::from(glyph_color[1]) * alpha + 127) / 255;
                            let b = (u16::from(glyph_color[2]) * alpha + 127) / 255;
                            let a = (u16::from(glyph_color[3]) * alpha + 127) / 255;
                            data[index * 4] = r as u8;
                            data[index * 4 + 1] = g as u8;
                            data[index * 4 + 2] = b as u8;
                            data[index * 4 + 3] = a as u8;
                        }
                    }
                    SwashContent::Color => {
                        for (index, chunk) in image.data.as_chunks::<4>().0.iter().enumerate() {
                            let alpha = u16::from(chunk[3]);
                            let r = (u16::from(chunk[2]) * alpha + 127) / 255;
                            let g = (u16::from(chunk[1]) * alpha + 127) / 255;
                            let b = (u16::from(chunk[0]) * alpha + 127) / 255;
                            data[index * 4] = r as u8;
                            data[index * 4 + 1] = g as u8;
                            data[index * 4 + 2] = b as u8;
                            data[index * 4 + 3] = chunk[3];
                        }
                    }
                    SwashContent::SubpixelMask => continue,
                }
                let Some(glyph_pixmap) =
                    IntSize::from_wh(width, height).and_then(|size| Pixmap::from_vec(data, size))
                else {
                    continue;
                };
                let draw_x = physical.x + image.placement.left;
                let draw_y = physical.y - image.placement.top + line_offset;
                pixmap.draw_pixmap(
                    draw_x,
                    draw_y,
                    glyph_pixmap.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
        }

        CachedText {
            text: text.to_string(),
            family,
            physical_size,
            weight,
            color,
            scale,
            pad,
            logical_width: max_width / scale,
            pixmap,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &mut self,
        target: &mut PixmapMut<'_>,
        text: &str,
        family: &'static str,
        x: f32,
        y: f32,
        size: f32,
        weight: Weight,
        color: [u8; 4],
        align: Align,
        scale: f32,
    ) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let scale = scale.max(1.0);
        let physical_size = size * scale;
        let index =
            self.cached_text_index(text, family, physical_size, weight, color, scale);
        let cached = &self.texts[index];
        let start_x = match align {
            Align::Left => x * scale,
            Align::Center => x * scale - cached.logical_width * scale * 0.5,
            Align::Right => x * scale - cached.logical_width * scale,
        };
        let top_y = y * scale;
        target.draw_pixmap(
            (start_x - cached.pad as f32).round() as i32,
            (top_y - cached.pad as f32).round() as i32,
            cached.pixmap.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        cached.logical_width
    }

    /// Desenha a região suja em `target` (RGBA pré-multiplicado do tamanho
    /// físico `width`×`height`). Devolve o retângulo físico alterado.
    #[allow(clippy::too_many_arguments)]
    pub fn render_region(
        &mut self,
        tokens: &ThemeTokens,
        model: &RenderModel,
        base: &Pixmap,
        target: &mut PixmapMut<'_>,
        width: u32,
        height: u32,
        scale: f32,
        dirty: Dirty,
    ) -> Option<RectPx> {
        let width = width.max(1);
        let height = height.max(1);
        let scale = scale.max(1.0);
        let logical_width = width as f32 / scale;
        let logical_height = height as f32 / scale;
        let geo = layout(model, logical_width, logical_height);
        let boxes = element_boxes(&geo, model, width, height, scale);
        let rect = resolve_dirty(&boxes, dirty, width, height)?;

        restore_base_region(base, target.data_mut(), width, rect);
        let full = dirty.is_full();
        let should_draw = |bounds: RectPx| {
            full || (!bounds.is_empty() && bounds.intersects(&rect))
        };

        let accent = tokens.accent_rgb;
        let has_bg_image = model.has_background;
        let text_primary = if has_bg_image {
            [255, 255, 255, 255]
        } else {
            [
                tokens.text_rgb[0],
                tokens.text_rgb[1],
                tokens.text_rgb[2],
                255,
            ]
        };
        let text_secondary = if has_bg_image {
            [255, 255, 255, 198]
        } else {
            [
                tokens.text_secondary_rgb[0],
                tokens.text_secondary_rgb[1],
                tokens.text_secondary_rgb[2],
                255,
            ]
        };
        let text_muted = if has_bg_image {
            [255, 255, 255, 184]
        } else {
            [
                tokens.text_muted_rgb[0],
                tokens.text_muted_rgb[1],
                tokens.text_muted_rgb[2],
                255,
            ]
        };
        let danger = [
            tokens.surfaces.danger_rgb[0],
            tokens.surfaces.danger_rgb[1],
            tokens.surfaces.danger_rgb[2],
            255,
        ];

        let cx = logical_width * 0.5;

        // -- Relógio e data --------------------------------------------------
        if boxes.clock.is_some_and(should_draw)
            && let (Some(clock_y), Some(date_y)) = (geo.clock_y, geo.date_y)
        {
            self.draw_text(
                target,
                &model.time,
                model.family,
                cx,
                clock_y,
                CLOCK_SIZE,
                Weight::SEMIBOLD,
                text_primary,
                Align::Center,
                scale,
            );
            self.draw_text(
                target,
                &model.date,
                model.family,
                cx,
                date_y,
                DATE_SIZE,
                Weight::NORMAL,
                text_secondary,
                Align::Center,
                scale,
            );
        }

        // -- Avatar circular com a inicial (igual ao fallback do greeter) ----
        if should_draw(boxes.avatar) {
            let (avatar_cx, avatar_cy) = geo.avatar_center;
            draw_circle(
                target,
                avatar_cx,
                avatar_cy + 4.0,
                AVATAR_SIZE * 0.5 + 1.0,
                [0, 0, 0, 70],
                scale,
            );
            draw_circle(
                target,
                avatar_cx,
                avatar_cy,
                AVATAR_SIZE * 0.5,
                [accent[0], accent[1], accent[2], 255],
                scale,
            );
            stroke_circle(
                target,
                avatar_cx,
                avatar_cy,
                AVATAR_SIZE * 0.5,
                1.0,
                [255, 255, 255, 46],
                scale,
            );
            let initial = model
                .display_name
                .chars()
                .next()
                .or_else(|| model.username.chars().next())
                .map(|ch| ch.to_uppercase().collect::<String>())
                .unwrap_or_else(|| "?".to_string());
            let initial_size = AVATAR_SIZE * 0.40;
            let initial_y = avatar_cy - (initial_size * 1.25) * 0.5;
            self.draw_text(
                target,
                &initial,
                model.family,
                avatar_cx,
                initial_y,
                initial_size,
                Weight::SEMIBOLD,
                readable_on(accent),
                Align::Center,
                scale,
            );
        }

        // -- Nome do usuário -------------------------------------------------
        if should_draw(boxes.name) {
            self.draw_text(
                target,
                &model.display_name,
                model.family,
                cx,
                geo.name_y,
                NAME_SIZE,
                Weight::SEMIBOLD,
                text_primary,
                Align::Center,
                scale,
            );
        }

        // -- Campo de senha --------------------------------------------------
        if should_draw(boxes.input) {
            let radius = model.input_radius.clamp(4.0, CONTROL_HEIGHT * 0.5);
            let input = geo.input;
            let (input_fill, placeholder_color, value_color, border_color) = if has_bg_image {
                (
                    [18, 20, 28, 184],
                    [255, 255, 255, 140],
                    [255, 255, 255, 255],
                    [accent[0], accent[1], accent[2], 255],
                )
            } else {
                (
                    [
                        tokens.text_rgb[0],
                        tokens.text_rgb[1],
                        tokens.text_rgb[2],
                        18,
                    ],
                    text_muted,
                    text_primary,
                    [accent[0], accent[1], accent[2], 255],
                )
            };
            draw_rounded_rect(
                target,
                input.x,
                input.y,
                input.width,
                input.height,
                radius,
                input_fill,
                scale,
            );
            stroke_rounded_rect(
                target,
                input.x,
                input.y,
                input.width,
                input.height,
                radius,
                1.5,
                border_color,
                scale,
            );

            let input_center_y = input.y + input.height * 0.5;
            if model.password_len == 0 {
                let y = text_centered_y(input.y, input.height, 13.5);
                self.draw_text(
                    target,
                    "Senha",
                    model.family,
                    cx,
                    y,
                    13.5,
                    Weight::NORMAL,
                    placeholder_color,
                    Align::Center,
                    scale,
                );
            } else {
                let max_dots = ((input.width - 32.0) / 9.0).floor().max(1.0) as usize;
                let visible = model.password_len.min(max_dots);
                let spacing = 9.0_f32;
                let total = (visible.saturating_sub(1)) as f32 * spacing;
                let start = cx - total * 0.5;
                for index in 0..visible {
                    draw_circle(
                        target,
                        start + index as f32 * spacing,
                        input_center_y,
                        3.1,
                        value_color,
                        scale,
                    );
                }
                if !model.authenticating {
                    let cursor_x = start + visible as f32 * spacing - spacing * 0.5 + 5.0;
                    fill_rect(
                        target,
                        cursor_x,
                        input_center_y - 7.0,
                        1.5,
                        14.0,
                        [value_color[0], value_color[1], value_color[2], 170],
                        scale,
                    );
                }
            }
        }

        // -- Botão principal -------------------------------------------------
        if should_draw(boxes.button) {
            let button = geo.button;
            let radius = model.input_radius.clamp(4.0, CONTROL_HEIGHT * 0.5);
            let accent_color = if model.hover_button && !model.authenticating {
                mix_color(accent, [255, 255, 255], 0.12)
            } else {
                accent
            };
            draw_rounded_rect(
                target,
                button.x,
                button.y,
                button.width,
                button.height,
                radius,
                [accent_color[0], accent_color[1], accent_color[2], 255],
                scale,
            );
            let button_label = if model.authenticating {
                "Desbloqueando…"
            } else {
                "Desbloquear"
            };
            let label_y = text_centered_y(button.y, button.height, 13.5);
            self.draw_text(
                target,
                button_label,
                model.family,
                cx,
                label_y,
                13.5,
                Weight::SEMIBOLD,
                readable_on(accent_color),
                Align::Center,
                scale,
            );
        }

        // -- Status / dica ---------------------------------------------------
        if should_draw(boxes.status) {
            let status_text = if model.authenticating {
                "Verificando…".to_string()
            } else if let Some(status) = model.status.as_deref().filter(|value| !value.is_empty()) {
                // Mantém o status em uma linha para o retângulo sujo cobrir
                // todo o texto mesmo se a mensagem do PAM tiver quebras.
                status.split_whitespace().collect::<Vec<_>>().join(" ")
            } else {
                "Pressione Enter para desbloquear".to_string()
            };
            let status_color = if !model.authenticating
                && model.status_is_error
                && model
                    .status
                    .as_deref()
                    .is_some_and(|value| !value.is_empty())
            {
                danger
            } else {
                text_muted
            };
            self.draw_text(
                target,
                &status_text,
                model.family,
                cx,
                geo.status_y,
                STATUS_SIZE,
                Weight::NORMAL,
                status_color,
                Align::Center,
                scale,
            );
        }

        Some(rect)
    }
}

fn restore_base_region(base: &Pixmap, target: &mut [u8], width: u32, rect: RectPx) {
    let total = width as usize * base.height() as usize * 4;
    if rect.x0 == 0
        && rect.y0 == 0
        && rect.x1 == width as i32
        && rect.y1 == base.height() as i32
    {
        let len = total.min(target.len()).min(base.data().len());
        target[..len].copy_from_slice(&base.data()[..len]);
        return;
    }
    let stride = width as usize * 4;
    let start_x = rect.x0 as usize * 4;
    let end_x = rect.x1 as usize * 4;
    for y in rect.y0 as usize..rect.y1 as usize {
        let row = y * stride;
        let start = row + start_x;
        let end = row + end_x;
        if end <= target.len() && end <= base.data().len() {
            target[start..end].copy_from_slice(&base.data()[start..end]);
        }
    }
}

fn text_centered_y(rect_y: f32, rect_height: f32, size: f32) -> f32 {
    rect_y + (rect_height - size * 1.25) * 0.5
}

fn to_color(rgba: [u8; 4]) -> Color {
    Color::from_rgba8(rgba[0], rgba[1], rgba[2], rgba[3])
}

fn fill_rect(
    pm: &mut PixmapMut<'_>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    rgba: [u8; 4],
    scale: f32,
) {
    let s = scale.max(1.0);
    let Some(rect) = Rect::from_xywh(x * s, y * s, width * s, height * s) else {
        return;
    };
    let paint = Paint {
        shader: Shader::SolidColor(to_color(rgba)),
        anti_alias: true,
        ..Default::default()
    };
    pm.fill_rect(rect, &paint, Transform::identity(), None);
}

fn rounded_rect_path(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    radius: f32,
) -> Option<tiny_skia::Path> {
    let radius = radius.max(0.0).min(width * 0.5).min(height * 0.5);
    let mut builder = PathBuilder::new();
    builder.move_to(x + radius, y);
    builder.line_to(x + width - radius, y);
    builder.quad_to(x + width, y, x + width, y + radius);
    builder.line_to(x + width, y + height - radius);
    builder.quad_to(x + width, y + height, x + width - radius, y + height);
    builder.line_to(x + radius, y + height);
    builder.quad_to(x, y + height, x, y + height - radius);
    builder.line_to(x, y + radius);
    builder.quad_to(x, y, x + radius, y);
    builder.close();
    builder.finish()
}

#[allow(clippy::too_many_arguments)]
fn draw_rounded_rect(
    pm: &mut PixmapMut<'_>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    radius: f32,
    rgba: [u8; 4],
    scale: f32,
) {
    let s = scale.max(1.0);
    let Some(path) = rounded_rect_path(x * s, y * s, width * s, height * s, radius * s) else {
        return;
    };
    let paint = Paint {
        shader: Shader::SolidColor(to_color(rgba)),
        anti_alias: true,
        ..Default::default()
    };
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

#[allow(clippy::too_many_arguments)]
fn stroke_rounded_rect(
    pm: &mut PixmapMut<'_>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    radius: f32,
    stroke_width: f32,
    rgba: [u8; 4],
    scale: f32,
) {
    let s = scale.max(1.0);
    let Some(path) = rounded_rect_path(x * s, y * s, width * s, height * s, radius * s) else {
        return;
    };
    let paint = Paint {
        shader: Shader::SolidColor(to_color(rgba)),
        anti_alias: true,
        ..Default::default()
    };
    let stroke = Stroke {
        width: stroke_width * s,
        ..Stroke::default()
    };
    pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn draw_circle(
    pm: &mut PixmapMut<'_>,
    cx: f32,
    cy: f32,
    radius: f32,
    rgba: [u8; 4],
    scale: f32,
) {
    let s = scale.max(1.0);
    let Some(path) = PathBuilder::from_circle(cx * s, cy * s, radius * s) else {
        return;
    };
    let paint = Paint {
        shader: Shader::SolidColor(to_color(rgba)),
        anti_alias: true,
        ..Default::default()
    };
    pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

fn stroke_circle(
    pm: &mut PixmapMut<'_>,
    cx: f32,
    cy: f32,
    radius: f32,
    stroke_width: f32,
    rgba: [u8; 4],
    scale: f32,
) {
    let s = scale.max(1.0);
    let Some(path) = PathBuilder::from_circle(cx * s, cy * s, radius * s) else {
        return;
    };
    let paint = Paint {
        shader: Shader::SolidColor(to_color(rgba)),
        anti_alias: true,
        ..Default::default()
    };
    let stroke = Stroke {
        width: stroke_width * s,
        ..Stroke::default()
    };
    pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn readable_on(rgb: [u8; 3]) -> [u8; 4] {
    let luminance = (0.2126 * f32::from(rgb[0])
        + 0.7152 * f32::from(rgb[1])
        + 0.0722 * f32::from(rgb[2]))
        / 255.0;
    if luminance > 0.6 {
        [18, 20, 24, 255]
    } else {
        [255, 255, 255, 255]
    }
}

fn mix_color(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    [mix(a[0], b[0]), mix(a[1], b[1]), mix(a[2], b[2])]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> RenderModel {
        RenderModel {
            username: "alice".into(),
            display_name: "Alice Silva".into(),
            password_len: 0,
            authenticating: false,
            status: None,
            status_is_error: false,
            hover_button: false,
            time: "12:34".into(),
            date: "Domingo, 27 de dezembro".into(),
            show_clock: true,
            input_radius: 16.0,
            has_background: false,
            family: "Inter",
        }
    }

    fn render_full(
        renderer: &mut Renderer,
        tokens: &ThemeTokens,
        model: &RenderModel,
        base: &Pixmap,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Pixmap {
        let mut pixmap = base.clone();
        {
            let mut target = pixmap.as_mut();
            renderer.render_region(
                tokens,
                model,
                base,
                &mut target,
                width,
                height,
                scale,
                Dirty::FULL,
            );
        }
        pixmap
    }

    #[test]
    fn layout_stays_centered_and_button_is_clickable() {
        let geo = layout(&model(), 1920.0, 1080.0);
        assert!(geo.clock_y.is_some());
        assert!(geo.input.x >= 0.0 && geo.input.x + geo.input.width <= 1920.0);
        assert!(geo.button.contains(960.0, geo.button.y + 10.0));
        assert!(!geo.button.contains(0.0, 0.0));
        assert!((geo.avatar_center.0 - 960.0).abs() < 0.01);
    }

    #[test]
    fn render_produces_opaque_pixels_and_respects_scale() {
        let tokens = ThemeTokens::rde_dark();
        let (base, has_bg) = build_base(&tokens, None, 0.35, 640, 360);
        assert!(!has_bg);
        let mut renderer = Renderer::new();
        let pm = render_full(&mut renderer, &tokens, &model(), &base, 640, 360, 1.0);
        assert_eq!(pm.width(), 640);
        assert_eq!(pm.height(), 360);
        assert_eq!(pm.data().len(), 640 * 360 * 4);
        // Fundo opaco (alpha 255) no canto.
        assert_eq!(pm.data()[3], 255);

        let (base2, _) = build_base(&tokens, None, 0.35, 1280, 720);
        let scaled = render_full(&mut renderer, &tokens, &model(), &base2, 1280, 720, 2.0);
        assert_eq!(scaled.width(), 1280);
        assert_eq!(scaled.height(), 720);
    }

    #[test]
    fn dirty_updates_match_a_full_redraw() {
        let tokens = ThemeTokens::rde_dark();
        for (width, height, scale) in [(640, 360, 1.0), (1280, 720, 2.0)] {
            let (base, _) = build_base(&tokens, None, 0.35, width, height);
            let mut renderer = Renderer::new();

            let state_a = model();
            let mut incremental =
                render_full(&mut renderer, &tokens, &state_a, &base, width, height, scale);

            // Digitação, hover, mudança de relógio e status em sequência, cada
            // um atualizando só sua região suja.
            let mut state_b = state_a.clone();
            state_b.password_len = 5;
            {
                let mut target = incremental.as_mut();
                let rect = renderer
                    .render_region(
                        &tokens,
                        &state_b,
                        &base,
                        &mut target,
                        width,
                        height,
                        scale,
                        Dirty::INPUT,
                    )
                    .expect("retângulo de entrada");
                assert!(rect.width() < width as i32 / 2);
                assert!(rect.height() < height as i32 / 2);
            }
            let expected_b =
                render_full(&mut renderer, &tokens, &state_b, &base, width, height, scale);
            assert_eq!(incremental.data(), expected_b.data());

            let mut state_c = state_b.clone();
            state_c.hover_button = true;
            state_c.authenticating = true;
            state_c.password_len = 0;
            let dirty_submit = Dirty::INPUT
                .union(Dirty::BUTTON)
                .union(Dirty::STATUS);
            {
                let mut target = incremental.as_mut();
                renderer
                    .render_region(
                        &tokens,
                        &state_c,
                        &base,
                        &mut target,
                        width,
                        height,
                        scale,
                        dirty_submit,
                    )
                    .expect("retângulo de envio");
            }
            let expected_c =
                render_full(&mut renderer, &tokens, &state_c, &base, width, height, scale);
            assert_eq!(incremental.data(), expected_c.data());

            let mut state_d = state_c.clone();
            state_d.authenticating = false;
            state_d.status = Some("Senha incorreta.".into());
            state_d.status_is_error = true;
            let dirty_error = Dirty::INPUT.union(Dirty::STATUS);
            {
                let mut target = incremental.as_mut();
                renderer
                    .render_region(
                        &tokens,
                        &state_d,
                        &base,
                        &mut target,
                        width,
                        height,
                        scale,
                        dirty_error,
                    )
                    .expect("retângulo de erro");
            }
            let expected_d =
                render_full(&mut renderer, &tokens, &state_d, &base, width, height, scale);
            assert_eq!(incremental.data(), expected_d.data());

            let mut state_e = state_d.clone();
            state_e.time = "12:35".into();
            {
                let mut target = incremental.as_mut();
                let rect = renderer
                    .render_region(
                        &tokens,
                        &state_e,
                        &base,
                        &mut target,
                        width,
                        height,
                        scale,
                        Dirty::CLOCK,
                    )
                    .expect("retângulo do relógio");
                assert!(rect.height() < height as i32 / 2);
            }
            let expected_e =
                render_full(&mut renderer, &tokens, &state_e, &base, width, height, scale);
            assert_eq!(incremental.data(), expected_e.data());
        }
    }

    #[test]
    fn date_is_formatted_in_portuguese() {
        use chrono::TimeZone;
        let now = Local.with_ymd_and_hms(2026, 12, 27, 15, 0, 0).unwrap();
        assert_eq!(date_text_pt(now), "Domingo, 27 de dezembro");
        assert_eq!(time_text(now), "15:00");
    }
}
