//! Linguagem simples de scripts do AutoClick.
//!
//! O script é texto puro, uma instrução por linha, com comentários iniciados
//! por `#` ou `//`. A sintaxe foi pensada para ser curta e legível:
//!
//! ```text
//! # move o ponteiro e clica 3 vezes, esperando 1 s entre os cliques
//! move 500 300
//! wait 500ms
//! repeat 3 {
//!     click left
//!     wait 1s
//! }
//! ```
//!
//! O parser vive em `rde-core` para que a UI valide o texto em tempo real e o
//! worker em `rde-platform` execute exatamente o mesmo programa.

use crate::config::AutoClickButton;
use std::fmt;

/// Tamanho máximo do texto de um script, em bytes.
pub const SCRIPT_MAX_CHARS: usize = 16 * 1024;
/// Profundidade máxima de blocos `repeat` aninhados.
pub const SCRIPT_MAX_DEPTH: usize = 8;
/// Total máximo de comandos depois de expandir os `repeat`.
pub const SCRIPT_MAX_STEPS: u64 = 100_000;
/// Repetições máximas em um único `repeat`.
pub const SCRIPT_MAX_REPEAT: u32 = 10_000;
/// Cliques máximos em um único comando `click`.
pub const SCRIPT_MAX_CLICKS_PER_COMMAND: u8 = 20;
/// Coordenada máxima aceita pelo parser (o worker limita ao tamanho da tela).
pub const SCRIPT_MAX_COORD: u32 = 100_000;
/// Espera máxima de um comando `wait` (24 horas).
pub const SCRIPT_MAX_WAIT_MS: u64 = 24 * 60 * 60 * 1000;

/// Script de exemplo oferecido na interface quando o editor está vazio.
pub const SCRIPT_EXAMPLE: &str = "\
# Exemplo: 3 cliques no centro da tela, a cada 1 segundo
# Ajuste as coordenadas (x y) para o ponto desejado.
move 960 540
wait 500ms
repeat 3 {
    click left
    wait 1s
}
";

/// Tecla suportada pelo comando `key` nos scripts do AutoClick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoClickKey {
    A, B, C, D, E, F, G, H, I, J, K, L, M,
    N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
    Num0, Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9,
    F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12,
    Enter,
    Space,
    Tab,
    Backspace,
    Delete,
    Insert,
    Escape,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    Ctrl,
    Shift,
    Alt,
    Super,
    Minus,
    Equal,
    Comma,
    Dot,
    Slash,
    Backslash,
    Semicolon,
}

impl AutoClickKey {
    pub const ALL: [Self; 74] = [
        Self::A, Self::B, Self::C, Self::D, Self::E, Self::F, Self::G, Self::H, Self::I,
        Self::J, Self::K, Self::L, Self::M, Self::N, Self::O, Self::P, Self::Q, Self::R,
        Self::S, Self::T, Self::U, Self::V, Self::W, Self::X, Self::Y, Self::Z,
        Self::Num0, Self::Num1, Self::Num2, Self::Num3, Self::Num4,
        Self::Num5, Self::Num6, Self::Num7, Self::Num8, Self::Num9,
        Self::F1, Self::F2, Self::F3, Self::F4, Self::F5, Self::F6,
        Self::F7, Self::F8, Self::F9, Self::F10, Self::F11, Self::F12,
        Self::Enter, Self::Space, Self::Tab, Self::Backspace, Self::Delete, Self::Insert,
        Self::Escape, Self::Home, Self::End, Self::PageUp, Self::PageDown,
        Self::Up, Self::Down, Self::Left, Self::Right,
        Self::Ctrl, Self::Shift, Self::Alt, Self::Super,
        Self::Minus, Self::Equal, Self::Comma, Self::Dot, Self::Slash, Self::Backslash,
        Self::Semicolon,
    ];

    pub fn is_modifier(self) -> bool {
        matches!(self, Self::Ctrl | Self::Shift | Self::Alt | Self::Super)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::A => "A", Self::B => "B", Self::C => "C", Self::D => "D",
            Self::E => "E", Self::F => "F", Self::G => "G", Self::H => "H",
            Self::I => "I", Self::J => "J", Self::K => "K", Self::L => "L",
            Self::M => "M", Self::N => "N", Self::O => "O", Self::P => "P",
            Self::Q => "Q", Self::R => "R", Self::S => "S", Self::T => "T",
            Self::U => "U", Self::V => "V", Self::W => "W", Self::X => "X",
            Self::Y => "Y", Self::Z => "Z",
            Self::Num0 => "0", Self::Num1 => "1", Self::Num2 => "2", Self::Num3 => "3",
            Self::Num4 => "4", Self::Num5 => "5", Self::Num6 => "6", Self::Num7 => "7",
            Self::Num8 => "8", Self::Num9 => "9",
            Self::F1 => "F1", Self::F2 => "F2", Self::F3 => "F3", Self::F4 => "F4",
            Self::F5 => "F5", Self::F6 => "F6", Self::F7 => "F7", Self::F8 => "F8",
            Self::F9 => "F9", Self::F10 => "F10", Self::F11 => "F11", Self::F12 => "F12",
            Self::Enter => "Enter",
            Self::Space => "Espaço",
            Self::Tab => "Tab",
            Self::Backspace => "Backspace",
            Self::Delete => "Delete",
            Self::Insert => "Insert",
            Self::Escape => "Esc",
            Self::Home => "Home",
            Self::End => "End",
            Self::PageUp => "PageUp",
            Self::PageDown => "PageDown",
            Self::Up => "Cima",
            Self::Down => "Baixo",
            Self::Left => "Esquerda",
            Self::Right => "Direita",
            Self::Ctrl => "Ctrl",
            Self::Shift => "Shift",
            Self::Alt => "Alt",
            Self::Super => "Super",
            Self::Minus => "-",
            Self::Equal => "=",
            Self::Comma => ",",
            Self::Dot => ".",
            Self::Slash => "/",
            Self::Backslash => "\\",
            Self::Semicolon => ";",
        }
    }

    pub fn parse(token: &str) -> Option<Self> {
        match token.to_ascii_lowercase().as_str() {
            "a" => Some(Self::A), "b" => Some(Self::B), "c" => Some(Self::C),
            "d" => Some(Self::D), "e" => Some(Self::E), "f" => Some(Self::F),
            "g" => Some(Self::G), "h" => Some(Self::H), "i" => Some(Self::I),
            "j" => Some(Self::J), "k" => Some(Self::K), "l" => Some(Self::L),
            "m" => Some(Self::M), "n" => Some(Self::N), "o" => Some(Self::O),
            "p" => Some(Self::P), "q" => Some(Self::Q), "r" => Some(Self::R),
            "s" => Some(Self::S), "t" => Some(Self::T), "u" => Some(Self::U),
            "v" => Some(Self::V), "w" => Some(Self::W), "x" => Some(Self::X),
            "y" => Some(Self::Y), "z" => Some(Self::Z),
            "0" => Some(Self::Num0), "1" => Some(Self::Num1), "2" => Some(Self::Num2),
            "3" => Some(Self::Num3), "4" => Some(Self::Num4), "5" => Some(Self::Num5),
            "6" => Some(Self::Num6), "7" => Some(Self::Num7), "8" => Some(Self::Num8),
            "9" => Some(Self::Num9),
            "f1" => Some(Self::F1), "f2" => Some(Self::F2), "f3" => Some(Self::F3),
            "f4" => Some(Self::F4), "f5" => Some(Self::F5), "f6" => Some(Self::F6),
            "f7" => Some(Self::F7), "f8" => Some(Self::F8), "f9" => Some(Self::F9),
            "f10" => Some(Self::F10), "f11" => Some(Self::F11), "f12" => Some(Self::F12),
            "enter" | "return" | "ret" => Some(Self::Enter),
            "space" | "espaco" | "espaço" => Some(Self::Space),
            "tab" => Some(Self::Tab),
            "backspace" | "bs" => Some(Self::Backspace),
            "delete" | "del" => Some(Self::Delete),
            "insert" | "ins" => Some(Self::Insert),
            "esc" | "escape" => Some(Self::Escape),
            "home" => Some(Self::Home),
            "end" | "fim" => Some(Self::End),
            "pageup" | "page_up" | "pgup" => Some(Self::PageUp),
            "pagedown" | "page_down" | "pgdn" => Some(Self::PageDown),
            "up" | "cima" => Some(Self::Up),
            "down" | "baixo" => Some(Self::Down),
            "left" | "esquerda" => Some(Self::Left),
            "right" | "direita" => Some(Self::Right),
            "ctrl" | "control" | "lctrl" => Some(Self::Ctrl),
            "shift" | "lshift" => Some(Self::Shift),
            "alt" | "lalt" => Some(Self::Alt),
            "super" | "meta" | "win" => Some(Self::Super),
            "-" | "minus" => Some(Self::Minus),
            "=" | "equal" => Some(Self::Equal),
            "," | "comma" => Some(Self::Comma),
            "." | "dot" | "period" => Some(Self::Dot),
            "/" | "slash" => Some(Self::Slash),
            "\\" | "backslash" => Some(Self::Backslash),
            ";" | "semicolon" => Some(Self::Semicolon),
            _ => None,
        }
    }
}

/// Uma instrução do script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptStep {
    /// Move o ponteiro para uma coordenada lógica da tela.
    Move { x: u32, y: u32 },
    /// Clica com o botão informado (ou o botão padrão do painel) `count` vezes.
    Click {
        button: Option<AutoClickButton>,
        count: u8,
    },
    /// Pressiona uma tecla (ou combinação como `ctrl+c`) `count` vezes.
    Key {
        modifiers: Vec<AutoClickKey>,
        key: AutoClickKey,
        count: u8,
    },
    /// Aguarda a quantidade de milissegundos indicada.
    Wait { ms: u64 },
    /// Repete o bloco `count` vezes.
    Repeat { count: u32, body: Vec<ScriptStep> },
}

/// Programa já validado pelo parser.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AutoClickScript {
    pub steps: Vec<ScriptStep>,
}

/// Resumo usado pela UI e pelos testes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScriptSummary {
    /// Comandos folha depois de expandir os blocos `repeat`.
    pub commands: u64,
    pub clicks: u64,
    pub keys: u64,
    pub moves: u64,
    pub wait_ms: u64,
}

impl ScriptSummary {
    /// Estimativa de duração usada apenas para orientar o usuário na UI.
    pub fn estimated_duration_ms(&self) -> u64 {
        self.wait_ms
            .saturating_add(self.clicks.saturating_mul(35))
            .saturating_add(self.keys.saturating_mul(35))
            .saturating_add(self.moves.saturating_mul(20))
    }
}

impl AutoClickScript {
    pub fn summary(&self) -> ScriptSummary {
        let mut summary = ScriptSummary::default();
        summarize_steps(&self.steps, 1, &mut summary);
        summary
    }
}

fn summarize_steps(steps: &[ScriptStep], multiplier: u64, summary: &mut ScriptSummary) {
    for step in steps {
        match step {
            ScriptStep::Move { .. } => {
                summary.commands = summary.commands.saturating_add(multiplier);
                summary.moves = summary.moves.saturating_add(multiplier);
            }
            ScriptStep::Click { count, .. } => {
                summary.commands = summary.commands.saturating_add(multiplier);
                summary.clicks = summary
                    .clicks
                    .saturating_add(multiplier.saturating_mul(u64::from(*count)));
            }
            ScriptStep::Key { count, .. } => {
                summary.commands = summary.commands.saturating_add(multiplier);
                summary.keys = summary
                    .keys
                    .saturating_add(multiplier.saturating_mul(u64::from(*count)));
            }
            ScriptStep::Wait { ms } => {
                summary.commands = summary.commands.saturating_add(multiplier);
                summary.wait_ms = summary
                    .wait_ms
                    .saturating_add(multiplier.saturating_mul(*ms));
            }
            ScriptStep::Repeat { count, body } => {
                summarize_steps(body, multiplier.saturating_mul(u64::from(*count)), summary);
            }
        }
    }
}

/// Erro de sintaxe com a linha (1-based) onde o problema foi encontrado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptError {
    pub line: usize,
    pub message: String,
}

impl ScriptError {
    pub fn new(line: usize, message: impl Into<String>) -> Self {
        Self {
            line,
            message: message.into(),
        }
    }
}

impl fmt::Display for ScriptError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line > 0 {
            write!(formatter, "Linha {}: {}", self.line, self.message)
        } else {
            formatter.write_str(&self.message)
        }
    }
}

impl std::error::Error for ScriptError {}

/// Resultado do parser, com os passos e o resumo prontos para a UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedScript {
    pub script: AutoClickScript,
    pub summary: ScriptSummary,
}

/// Valida e interpreta o texto do script.
pub fn parse_script(source: &str) -> Result<AutoClickScript, ScriptError> {
    parse_script_detailed(source).map(|parsed| parsed.script)
}

/// Igual a [`parse_script`], mas devolve também o resumo para evitar uma
/// segunda varredura na view.
pub fn parse_script_detailed(source: &str) -> Result<ParsedScript, ScriptError> {
    if source.len() > SCRIPT_MAX_CHARS {
        return Err(ScriptError::new(
            0,
            format!(
                "O script é muito longo (máximo de {} KB).",
                SCRIPT_MAX_CHARS / 1024
            ),
        ));
    }

    let lines = collect_lines(source);
    if lines.is_empty() {
        return Err(ScriptError::new(0, "O script está vazio."));
    }

    let mut cursor = 0;
    let steps = parse_block(&lines, &mut cursor, 0, None)?;
    if steps.is_empty() {
        return Err(ScriptError::new(0, "O script está vazio."));
    }

    let script = AutoClickScript { steps };
    let summary = script.summary();
    Ok(ParsedScript { script, summary })
}

#[derive(Debug, Clone)]
struct SourceLine {
    number: usize,
    text: String,
}

fn collect_lines(source: &str) -> Vec<SourceLine> {
    source
        .lines()
        .enumerate()
        .filter_map(|(index, raw)| {
            let without_comment = strip_comment(raw).trim();
            if without_comment.is_empty() {
                None
            } else {
                Some(SourceLine {
                    number: index + 1,
                    text: without_comment.to_string(),
                })
            }
        })
        .collect()
}

fn strip_comment(line: &str) -> &str {
    let hash = line.find('#');
    let slash = line.find("//");
    let cut = match (hash, slash) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    match cut {
        Some(index) => &line[..index],
        None => line,
    }
}

fn parse_block(
    lines: &[SourceLine],
    cursor: &mut usize,
    depth: usize,
    open_line: Option<usize>,
) -> Result<Vec<ScriptStep>, ScriptError> {
    let mut steps = Vec::new();
    let mut expanded: u64 = 0;

    while *cursor < lines.len() {
        let line = &lines[*cursor];
        *cursor += 1;

        if line.text == "}" {
            if depth == 0 {
                return Err(ScriptError::new(
                    line.number,
                    "não há bloco aberto para fechar com '}'.",
                ));
            }
            return Ok(steps);
        }

        let first = line
            .text
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();

        if matches!(first.as_str(), "repeat" | "repetir" | "repita") {
            let count = parse_repeat_header(line)?;
            if depth >= SCRIPT_MAX_DEPTH {
                return Err(ScriptError::new(
                    line.number,
                    format!(
                        "Blocos repeat aninhados demais (máximo de {} níveis).",
                        SCRIPT_MAX_DEPTH
                    ),
                ));
            }
            let body = parse_block(lines, cursor, depth + 1, Some(line.number))?;
            if body.is_empty() {
                return Err(ScriptError::new(
                    line.number,
                    "O bloco repeat está vazio. Coloque ao menos um comando dentro dele.",
                ));
            }
            let body_steps = expanded_commands(&body);
            let total = body_steps.saturating_mul(u64::from(count));
            if total > SCRIPT_MAX_STEPS {
                return Err(ScriptError::new(
                    line.number,
                    format!(
                        "O script ultrapassa o limite de {} comandos depois de repetir.",
                        SCRIPT_MAX_STEPS
                    ),
                ));
            }
            expanded = expanded.saturating_add(total);
            if expanded > SCRIPT_MAX_STEPS {
                return Err(ScriptError::new(
                    line.number,
                    format!(
                        "O script ultrapassa o limite de {} comandos depois de repetir.",
                        SCRIPT_MAX_STEPS
                    ),
                ));
            }
            steps.push(ScriptStep::Repeat { count, body });
            continue;
        }

        if line.text.ends_with('{') {
            return Err(ScriptError::new(
                line.number,
                "Para abrir um bloco use 'repeat N {'. Outros comandos não aceitam '{'.",
            ));
        }
        if line.text.contains('{') || line.text.contains('}') {
            return Err(ScriptError::new(
                line.number,
                "As chaves '{' e '}' devem ficar sozinhas: abra com 'repeat N {' e feche com '}'.",
            ));
        }

        let step = parse_step(line)?;
        expanded = expanded.saturating_add(step_commands(&step));
        if expanded > SCRIPT_MAX_STEPS {
            return Err(ScriptError::new(
                line.number,
                format!(
                    "O script ultrapassa o limite de {} comandos.",
                    SCRIPT_MAX_STEPS
                ),
            ));
        }
        steps.push(step);
    }

    if depth > 0 {
        let line = open_line.unwrap_or(0);
        return Err(ScriptError::new(line, "Bloco repeat sem '}' para fechar."));
    }
    Ok(steps)
}

fn expanded_commands(steps: &[ScriptStep]) -> u64 {
    let mut total = 0u64;
    for step in steps {
        match step {
            ScriptStep::Repeat { count, body } => {
                total =
                    total.saturating_add(expanded_commands(body).saturating_mul(u64::from(*count)));
            }
            _ => total = total.saturating_add(step_commands(step)),
        }
    }
    total
}

fn step_commands(step: &ScriptStep) -> u64 {
    match step {
        ScriptStep::Move { .. }
        | ScriptStep::Click { .. }
        | ScriptStep::Key { .. }
        | ScriptStep::Wait { .. } => 1,
        ScriptStep::Repeat { count, body } => {
            expanded_commands(body).saturating_mul(u64::from(*count))
        }
    }
}

fn parse_repeat_header(line: &SourceLine) -> Result<u32, ScriptError> {
    let tokens: Vec<&str> = line.text.split_whitespace().collect();
    if tokens.len() != 3 || tokens[2] != "{" {
        return Err(ScriptError::new(
            line.number,
            "Use o formato 'repeat N {' (o '{' fica no fim da linha) e feche o bloco com '}'.",
        ));
    }
    let count = tokens[1].parse::<u32>().map_err(|_| {
        ScriptError::new(
            line.number,
            "A quantidade de repetições precisa ser um número inteiro.",
        )
    })?;
    if !(1..=SCRIPT_MAX_REPEAT).contains(&count) {
        return Err(ScriptError::new(
            line.number,
            format!("Use entre 1 e {SCRIPT_MAX_REPEAT} repetições."),
        ));
    }
    Ok(count)
}

fn parse_step(line: &SourceLine) -> Result<ScriptStep, ScriptError> {
    let tokens: Vec<&str> = line
        .text
        .split(|ch: char| ch.is_whitespace() || ch == ',')
        .filter(|token| !token.is_empty())
        .collect();
    let Some(command) = tokens.first() else {
        return Err(ScriptError::new(line.number, "Comando vazio."));
    };
    let command = command.to_ascii_lowercase();
    let args = &tokens[1..];

    match command.as_str() {
        "move" | "mover" | "mova" => parse_move(line, args),
        "click" | "clicar" | "clique" => parse_click(line, args),
        "key" | "tecla" | "press" | "pressionar" => parse_key(line, args),
        "wait" | "esperar" | "espere" | "sleep" | "aguardar" => parse_wait(line, args),
        "repeat" | "repetir" | "repita" => Err(ScriptError::new(
            line.number,
            "O comando repeat precisa abrir um bloco com '{' no fim da linha.",
        )),
        _ => Err(ScriptError::new(
            line.number,
            format!("Comando desconhecido '{command}'. Use move, click, key, wait ou repeat."),
        )),
    }
}

fn parse_move(line: &SourceLine, args: &[&str]) -> Result<ScriptStep, ScriptError> {
    let args = match args.first().map(|token| token.to_ascii_lowercase()) {
        Some(token) if matches!(token.as_str(), "to" | "para" | "em") => &args[1..],
        _ => args,
    };
    if args.len() != 2 {
        return Err(ScriptError::new(
            line.number,
            "Use 'move X Y', por exemplo: move 500 300.",
        ));
    }
    let x = parse_coordinate(line, args[0], "X")?;
    let y = parse_coordinate(line, args[1], "Y")?;
    Ok(ScriptStep::Move { x, y })
}

fn parse_coordinate(line: &SourceLine, token: &str, axis: &str) -> Result<u32, ScriptError> {
    let value = token.parse::<u32>().map_err(|_| {
        ScriptError::new(
            line.number,
            format!(
                "Coordenada {axis} inválida ('{token}'). Use um inteiro entre 0 e {SCRIPT_MAX_COORD}."
            ),
        )
    })?;
    if value > SCRIPT_MAX_COORD {
        return Err(ScriptError::new(
            line.number,
            format!("Coordenada {axis} muito grande ({value}). O máximo é {SCRIPT_MAX_COORD}."),
        ));
    }
    Ok(value)
}

fn parse_click(line: &SourceLine, args: &[&str]) -> Result<ScriptStep, ScriptError> {
    let mut button = None;
    let mut count = None;

    for token in args {
        if let Some(parsed) = parse_button(token) {
            if button.is_some() {
                return Err(ScriptError::new(
                    line.number,
                    "Informe apenas um botão no comando click.",
                ));
            }
            button = Some(parsed);
            continue;
        }
        if let Ok(value) = token.parse::<u32>() {
            if count.is_some() {
                return Err(ScriptError::new(
                    line.number,
                    "Informe apenas uma quantidade no comando click.",
                ));
            }
            if !(1..=u32::from(SCRIPT_MAX_CLICKS_PER_COMMAND)).contains(&value) {
                return Err(ScriptError::new(
                    line.number,
                    format!(
                        "A quantidade de cliques deve ficar entre 1 e {}.",
                        SCRIPT_MAX_CLICKS_PER_COMMAND
                    ),
                ));
            }
            count = Some(value as u8);
            continue;
        }
        return Err(ScriptError::new(
            line.number,
            format!(
                "Argumento inválido em click: '{token}'. Use um botão (left, right, middle) e/ou a quantidade."
            ),
        ));
    }

    Ok(ScriptStep::Click {
        button,
        count: count.unwrap_or(1),
    })
}

fn parse_key(line: &SourceLine, args: &[&str]) -> Result<ScriptStep, ScriptError> {
    if args.is_empty() || args.len() > 2 {
        return Err(ScriptError::new(
            line.number,
            "Use 'key <tecla>' ou 'key ctrl+c [vezes]', por exemplo: key enter.",
        ));
    }
    let combo_parts: Vec<&str> = args[0].split('+').collect();
    if combo_parts.iter().any(|part| part.is_empty()) {
        return Err(ScriptError::new(
            line.number,
            format!("Combinação de tecla inválida: '{}'.", args[0]),
        ));
    }

    let mut modifiers = Vec::new();
    for part in &combo_parts[..combo_parts.len() - 1] {
        let Some(key) = AutoClickKey::parse(part) else {
            return Err(ScriptError::new(
                line.number,
                format!("Tecla desconhecida: '{part}'."),
            ));
        };
        if !key.is_modifier() {
            return Err(ScriptError::new(
                line.number,
                format!("'{part}' não é um modificador válido (use ctrl, shift, alt ou super)."),
            ));
        }
        if !modifiers.contains(&key) {
            modifiers.push(key);
        }
    }

    let last = combo_parts[combo_parts.len() - 1];
    let Some(key) = AutoClickKey::parse(last) else {
        return Err(ScriptError::new(
            line.number,
            format!("Tecla desconhecida: '{last}'."),
        ));
    };

    let count = if let Some(count_tok) = args.get(1) {
        let value = count_tok.parse::<u32>().map_err(|_| {
            ScriptError::new(
                line.number,
                format!("Quantidade inválida em key: '{count_tok}'. Use um inteiro entre 1 e {SCRIPT_MAX_CLICKS_PER_COMMAND}."),
            )
        })?;
        if !(1..=u32::from(SCRIPT_MAX_CLICKS_PER_COMMAND)).contains(&value) {
            return Err(ScriptError::new(
                line.number,
                format!(
                    "A quantidade de pressionamentos deve ficar entre 1 e {}.",
                    SCRIPT_MAX_CLICKS_PER_COMMAND
                ),
            ));
        }
        value as u8
    } else {
        1
    };

    Ok(ScriptStep::Key {
        modifiers,
        key,
        count,
    })
}

fn parse_button(token: &str) -> Option<AutoClickButton> {
    match token.to_ascii_lowercase().as_str() {
        "left" | "l" | "esquerdo" | "esquerda" | "botao-esquerdo" => Some(AutoClickButton::Left),
        "right" | "r" | "direito" | "direita" | "botao-direito" => Some(AutoClickButton::Right),
        "middle" | "m" | "meio" | "central" | "botao-meio" => Some(AutoClickButton::Middle),
        _ => None,
    }
}

fn parse_wait(line: &SourceLine, args: &[&str]) -> Result<ScriptStep, ScriptError> {
    let (number, suffix) = match args {
        [single] => split_duration_token(single),
        [number, suffix] => (*number, *suffix),
        _ => {
            return Err(ScriptError::new(
                line.number,
                "Use 'wait 500ms' ou 'wait 1s', por exemplo.",
            ));
        }
    };

    if number.is_empty() {
        return Err(ScriptError::new(
            line.number,
            "Informe a duração da espera, por exemplo: wait 500ms ou wait 1s.",
        ));
    }
    let value = number.parse::<f64>().map_err(|_| {
        ScriptError::new(
            line.number,
            format!("Duração inválida em wait: '{number}'."),
        )
    })?;
    if !value.is_finite() || value < 0.0 {
        return Err(ScriptError::new(
            line.number,
            "A duração da espera precisa ser um número positivo.",
        ));
    }

    let factor = match suffix.to_ascii_lowercase().as_str() {
        "" | "ms" | "msec" | "milissegundo" | "milissegundos" => 1.0,
        "s" | "seg" | "segundo" | "segundos" => 1_000.0,
        "m" | "min" | "minuto" | "minutos" => 60_000.0,
        _ => {
            return Err(ScriptError::new(
                line.number,
                format!("Unidade de tempo desconhecida em wait: '{suffix}'. Use ms, s ou min."),
            ));
        }
    };

    let millis = (value * factor).round();
    if !millis.is_finite() || millis < 0.0 || millis > SCRIPT_MAX_WAIT_MS as f64 {
        return Err(ScriptError::new(
            line.number,
            "A espera máxima é de 24 horas.",
        ));
    }
    Ok(ScriptStep::Wait { ms: millis as u64 })
}

fn split_duration_token(token: &str) -> (&str, &str) {
    let split = token
        .char_indices()
        .rev()
        .find(|(_, ch)| ch.is_ascii_alphabetic())
        .map(|(index, _)| {
            let mut start = index;
            for (i, ch) in token.char_indices().rev() {
                if ch.is_ascii_alphabetic() {
                    start = i;
                } else {
                    break;
                }
            }
            start
        })
        .unwrap_or(token.len());
    token.split_at(split)
}

/// Formata uma duração em milissegundos para a UI e para os rótulos de passo.
pub fn format_script_duration(ms: u64) -> String {
    if ms < 1_000 {
        return format!("{ms} ms");
    }
    if ms < 60_000 {
        let seconds = ms as f64 / 1_000.0;
        if ms % 1_000 == 0 {
            return format!("{} s", ms / 1_000);
        }
        return format!("{seconds:.1} s").replace('.', ",");
    }
    let total_seconds = ms / 1_000;
    let minutes = total_seconds / 60;
    let seconds = total_seconds % 60;
    if seconds == 0 {
        format!("{minutes} min")
    } else {
        format!("{minutes} min {seconds} s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands_comments_and_repeat() {
        let script = parse_script(
            r#"
            # comentário
            move 100, 200 // outro comentário
            click left 2
            wait 1.5s
            repeat 3 {
                click right
                wait 250 ms
            }
            "#,
        )
        .unwrap();
        assert_eq!(
            script.steps,
            vec![
                ScriptStep::Move { x: 100, y: 200 },
                ScriptStep::Click {
                    button: Some(AutoClickButton::Left),
                    count: 2,
                },
                ScriptStep::Wait { ms: 1_500 },
                ScriptStep::Repeat {
                    count: 3,
                    body: vec![
                        ScriptStep::Click {
                            button: Some(AutoClickButton::Right),
                            count: 1,
                        },
                        ScriptStep::Wait { ms: 250 },
                    ],
                },
            ]
        );
    }

    #[test]
    fn parses_portuguese_aliases() {
        let script = parse_script(
            "mover para 10 20\nclicar esquerdo 3\nesperar 2 segundos\nrepetir 2 {\n  clique meio\n}",
        )
        .unwrap();
        let summary = script.summary();
        assert_eq!(summary.moves, 1);
        assert_eq!(summary.clicks, 3 + 2);
        assert_eq!(summary.wait_ms, 2_000);
    }

    #[test]
    fn click_uses_default_button_and_accepts_order() {
        let script = parse_script("click\nclick 4 right\nclick 2").unwrap();
        assert_eq!(
            script.steps,
            vec![
                ScriptStep::Click {
                    button: None,
                    count: 1,
                },
                ScriptStep::Click {
                    button: Some(AutoClickButton::Right),
                    count: 4,
                },
                ScriptStep::Click {
                    button: None,
                    count: 2,
                },
            ]
        );
    }

    #[test]
    fn wait_formats_and_accepts_units() {
        let script = parse_script("wait 500\nwait 2s\nwait 1min\nwait 0.25s").unwrap();
        assert_eq!(
            script.steps,
            vec![
                ScriptStep::Wait { ms: 500 },
                ScriptStep::Wait { ms: 2_000 },
                ScriptStep::Wait { ms: 60_000 },
                ScriptStep::Wait { ms: 250 },
            ]
        );
        assert_eq!(format_script_duration(500), "500 ms");
        assert_eq!(format_script_duration(1_000), "1 s");
        assert_eq!(format_script_duration(1_500), "1,5 s");
        assert_eq!(format_script_duration(65_000), "1 min 5 s");
    }

    #[test]
    fn summary_expands_nested_repeats() {
        let script = parse_script(
            "repeat 2 {\n  repeat 3 {\n    move 1 2\n    click left 2\n    wait 100ms\n  }\n}",
        )
        .unwrap();
        let summary = script.summary();
        assert_eq!(summary.commands, 18);
        assert_eq!(summary.moves, 6);
        assert_eq!(summary.clicks, 12);
        assert_eq!(summary.wait_ms, 600);
        assert_eq!(summary.estimated_duration_ms(), 600 + 12 * 35 + 6 * 20);
    }

    #[test]
    fn empty_script_is_rejected() {
        let err = parse_script("  # só comentário\n\n").unwrap_err();
        assert_eq!(err.line, 0);
        assert!(err.to_string().contains("vazio"));
    }

    #[test]
    fn syntax_errors_report_the_line() {
        let err = parse_script("move 10 20\nvoar 1\n").unwrap_err();
        assert_eq!(err.line, 2);
        assert!(err.message.contains("desconhecido"));

        let err = parse_script("repeat 2 {\n  click left\n").unwrap_err();
        assert_eq!(err.line, 1);
        assert!(err.message.contains("sem '}'"));

        let err = parse_script("}\n").unwrap_err();
        assert_eq!(err.line, 1);
        assert!(err.message.contains("não há bloco"));

        let err = parse_script("click left 999\n").unwrap_err();
        assert_eq!(err.line, 1);
        assert!(err.message.contains("entre 1 e 20"));

        let err = parse_script("move -1 20\n").unwrap_err();
        assert_eq!(err.line, 1);
        assert!(err.message.contains("Coordenada X inválida"));
    }

    #[test]
    fn rejects_repeat_that_expands_too_much() {
        let err =
            parse_script("repeat 10000 {\n  repeat 10000 {\n    click left\n  }\n}").unwrap_err();
        assert!(err.message.contains("limite"));
    }

    #[test]
    fn rejects_too_long_source() {
        let source = "click left\n".repeat(SCRIPT_MAX_CHARS / 10);
        let err = parse_script(&source).unwrap_err();
        assert!(err.message.contains("muito longo"));
    }

    #[test]
    fn parses_key_commands_combos_and_aliases() {
        let script = parse_script(
            "wait 7200s\nkey enter\ntecla espaco 2\nkey ctrl+shift+s\nkey f5\n",
        )
        .unwrap();
        assert_eq!(
            script.steps,
            vec![
                ScriptStep::Wait { ms: 7_200_000 },
                ScriptStep::Key {
                    modifiers: vec![],
                    key: AutoClickKey::Enter,
                    count: 1,
                },
                ScriptStep::Key {
                    modifiers: vec![],
                    key: AutoClickKey::Space,
                    count: 2,
                },
                ScriptStep::Key {
                    modifiers: vec![AutoClickKey::Ctrl, AutoClickKey::Shift],
                    key: AutoClickKey::S,
                    count: 1,
                },
                ScriptStep::Key {
                    modifiers: vec![],
                    key: AutoClickKey::F5,
                    count: 1,
                },
            ]
        );
        let summary = script.summary();
        assert_eq!(summary.commands, 5);
        assert_eq!(summary.keys, 5);
        assert_eq!(summary.clicks, 0);
        assert_eq!(summary.wait_ms, 7_200_000);
    }

    #[test]
    fn rejects_invalid_key_commands() {
        assert!(parse_script("key").is_err());
        assert!(parse_script("key nonexistent").is_err());
        assert!(parse_script("key enter+a").is_err());
        assert!(parse_script("key ctrl+").is_err());
        assert!(parse_script("key enter 99").is_err());
    }
}
