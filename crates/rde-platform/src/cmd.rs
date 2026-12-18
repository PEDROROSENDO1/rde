//! Execução de comandos externos com timeout e captura de saída.
//!
//! As integrações de sistema (energia, rede, Bluetooth, apps padrão e conta)
//! chamam ferramentas de linha de comando em `Task`s assíncronas. Este módulo
//! centraliza spawn, leitura de stdout/stderr e timeout para que um comando
//! travado nunca deixe a interface presa em “Carregando…”.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Saída capturada de um comando.
#[derive(Debug, Clone)]
pub(crate) struct CmdOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CmdOutput {
    /// Mensagem curta e legível para o usuário (última linha de stderr ou
    /// stdout, que costuma conter o motivo real do erro).
    pub(crate) fn message(&self) -> String {
        for text in [self.stderr.as_str(), self.stdout.as_str()] {
            let text = text.trim();
            if !text.is_empty() {
                return text.lines().last().unwrap_or(text).trim().to_string();
            }
        }
        match self.code {
            Some(code) => format!("o comando terminou com código {code}"),
            None => "o comando foi encerrado sem código de saída".to_string(),
        }
    }
}

/// Executa `program` com argumentos, stdin opcional e timeout.
///
/// `stdin` é escrito antes de começar a acompanhar a saída; senhas nunca
/// aparecem na linha de comando (visíveis em `ps`).
pub(crate) fn run(
    program: &str,
    args: &[&str],
    stdin: Option<&str>,
    timeout: Duration,
) -> Result<CmdOutput, String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = command.spawn().map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => format!("'{program}' não está instalado"),
        _ => format!("falha ao executar {program}: {err}"),
    })?;

    if let Some(data) = stdin
        && let Some(mut pipe) = child.stdin.take()
    {
        let _ = pipe.write_all(data.as_bytes());
        // Fecha o stdin para o comando ver EOF.
    }

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let out_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stdout_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let err_reader = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stderr_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("tempo esgotado ao executar {program}"));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("falha ao aguardar {program}: {err}"));
            }
        }
    };

    let stdout = out_reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();
    Ok(CmdOutput {
        success: status.success(),
        code: status.code(),
        stdout: String::from_utf8_lossy(&stdout).trim().to_string(),
        stderr: String::from_utf8_lossy(&stderr).trim().to_string(),
    })
}

/// Igual a [`run`], mas devolve erro quando o comando termina sem sucesso e
/// retorna apenas o stdout.
pub(crate) fn run_ok(
    program: &str,
    args: &[&str],
    stdin: Option<&str>,
    timeout: Duration,
) -> Result<String, String> {
    let output = run(program, args, stdin, timeout)?;
    if output.success {
        Ok(output.stdout)
    } else {
        Err(output.message())
    }
}

/// O executável existe em algum diretório do `PATH`?
pub(crate) fn has_tool(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|dir| {
            let candidate = dir.join(program);
            candidate.is_file()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_binary_is_reported_in_portuguese() {
        let err = run(
            "__rde_comando_inexistente__",
            &[],
            None,
            Duration::from_millis(200),
        )
        .unwrap_err();
        assert!(err.contains("não está instalado"), "{err}");
    }

    #[test]
    fn captures_stdout_and_stdin() {
        let out = run("cat", &[], Some("linha-secreta\n"), Duration::from_secs(2)).expect("cat");
        assert!(out.success);
        assert_eq!(out.stdout, "linha-secreta");
    }

    #[test]
    fn error_message_prefers_stderr() {
        let out = run(
            "sh",
            &["-c", "echo detalhe; echo falhou >&2; exit 3"],
            None,
            Duration::from_secs(2),
        )
        .expect("sh");
        assert!(!out.success);
        assert_eq!(out.code, Some(3));
        assert_eq!(out.message(), "falhou");
    }
}
