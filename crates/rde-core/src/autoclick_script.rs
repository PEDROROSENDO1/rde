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
    pub moves: u64,
    pub wait_ms: u64,
}

impl ScriptSummary {
    /// Estimativa de duração usada apenas para orientar o usuário na UI.
    pub fn estimated_duration_ms(&self) -> u64 {
        self.wait_ms
            .saturating_add(self.clicks.saturating_mul(35))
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
        ScriptStep::Move { .. } | ScriptStep::Click { .. } | ScriptStep::Wait { .. } => 1,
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
        "wait" | "esperar" | "espere" | "sleep" | "aguardar" => parse_wait(line, args),
        "repeat" | "repetir" | "repita" => Err(ScriptError::new(
            line.number,
            "O comando repeat precisa abrir um bloco com '{' no fim da linha.",
        )),
        _ => Err(ScriptError::new(
            line.number,
            format!("Comando desconhecido '{command}'. Use move, click, wait ou repeat."),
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
}
