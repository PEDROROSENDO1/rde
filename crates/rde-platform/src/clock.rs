//! Relógio alinhado ao segundo/minuto.
//!
//! `iced::time::every` dispara a cada N segundos contados do boot. Para o
//! relógio queremos acordar exatamente na virada do segundo (ou do minuto),
//! então calculamos o tempo restante até o próximo limite e dormimos.
//!
//! Sem segundos visíveis isso reduz os wakeups de 86.400/dia para 1.440/dia.
//! O stream devolve `()`; o shell decide qual mensagem emitir.

use futures::Stream;
use futures::channel::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Emite na virada de cada segundo (`show_seconds`) ou minuto.
pub fn clock_watch(show_seconds: bool) -> impl Stream<Item = ()> {
    // Capacidade 1: se a UI ficar ocupada, o próximo tick substitui o anterior
    // em vez de acumular uma fila de relógios atrasados.
    let (mut sender, receiver) = mpsc::channel(1);

    std::thread::spawn(move || {
        loop {
            std::thread::sleep(until_next_tick(show_seconds));
            match sender.try_send(()) {
                Ok(()) => {}
                Err(err) if err.is_disconnected() => break,
                // Fila cheia: o receiver ainda tem um tick pendente; descarta.
                Err(_) => {}
            }
        }
    });

    receiver
}

fn until_next_tick(show_seconds: bool) -> Duration {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    until_next_tick_at(show_seconds, elapsed)
}

fn until_next_tick_at(show_seconds: bool, elapsed: Duration) -> Duration {
    let nanos = elapsed.subsec_nanos() as u64;
    let seconds = elapsed.as_secs() % 60;

    if show_seconds {
        Duration::from_nanos(1_000_000_000 - nanos.min(999_999_999))
    } else {
        Duration::from_nanos((60 - seconds) * 1_000_000_000 - nanos.min(999_999_999))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligns_to_next_second() {
        let elapsed = Duration::from_millis(10_250);
        assert_eq!(
            until_next_tick_at(true, elapsed),
            Duration::from_millis(750)
        );

        let exact = Duration::from_millis(10_000);
        assert_eq!(until_next_tick_at(true, exact), Duration::from_secs(1));
    }

    #[test]
    fn aligns_to_next_minute() {
        // 10,25 s dentro do minuto → faltam 49,75 s.
        let elapsed = Duration::from_millis(10_250);
        assert_eq!(
            until_next_tick_at(false, elapsed),
            Duration::from_millis(49_750)
        );

        // Imediatamente antes da virada → 1 ms, nunca zero.
        let almost = Duration::from_millis(59_999);
        assert_eq!(until_next_tick_at(false, almost), Duration::from_millis(1));
    }
}
