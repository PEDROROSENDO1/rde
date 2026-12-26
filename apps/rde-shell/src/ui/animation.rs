//! Transições curtas e contextuais das superfícies do shell.
//!
//! Cada superfície escolhe a curva e a duração que combinam com a sua
//! entrada: o Launchpad sobe suave e amplo, o Control Center desliza da borda
//! direita e menus/diálogos surgem logo abaixo da barra assentando no lugar. Só
//! o cartão se move — o fundo que captura o clique fora fica parado, evitando
//! que a animação revele/desloque a headerbar. O relógio é o mesmo do loop do
//! iced; quando nenhuma transição está ativa o shell não pede frames extras.

use std::time::{Duration, Instant};

/// Curvas de aceleração usadas pelas transições.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Curve {
    Cubic,
    Quint,
    Back,
}

impl Curve {
    fn sample(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Cubic => 1.0 - (1.0 - t).powi(3),
            Self::Quint => 1.0 - (1.0 - t).powi(5),
            Self::Back => {
                const C1: f32 = 1.70158;
                const C3: f32 = C1 + 1.0;
                1.0 + C3 * (t - 1.0).powi(3) + C1 * (t - 1.0).powi(2)
            }
        }
    }
}

/// Valor animado de 0 a 1 com destino mutável.
#[derive(Debug, Clone, Copy)]
pub struct Tween {
    value: f32,
    from: f32,
    target: f32,
    started: Instant,
    duration: Duration,
    curve: Curve,
}

impl Tween {
    pub fn new(duration: Duration, curve: Curve) -> Self {
        let now = Instant::now();
        Self {
            value: 0.0,
            from: 0.0,
            target: 0.0,
            started: now,
            duration,
            curve,
        }
    }

    pub fn value(&self) -> f32 {
        self.value
    }

    pub fn set_target(&mut self, target: f32, now: Instant) {
        let target = target.clamp(0.0, 1.0);
        if (self.target - target).abs() < f32::EPSILON {
            return;
        }
        self.from = self.value;
        self.target = target;
        self.started = now;
    }

    /// Reinicia a transição sem animar (usado ao abrir uma superfície nova).
    pub fn reset(&mut self, value: f32) {
        self.value = value.clamp(0.0, 1.0);
        self.from = self.value;
        self.target = self.value;
        self.started = Instant::now();
    }

    pub fn is_active(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) < self.duration
            && (self.value - self.target).abs() > 0.001
    }

    /// Ainda há diferença entre o valor atual e o alvo (mesmo depois do
    /// prazo, antes do último `step` assentar o valor final).
    pub fn is_settling(&self) -> bool {
        (self.value - self.target).abs() > 0.001
    }

    /// Avança a transição; devolve `true` enquanto ainda houver frames.
    pub fn step(&mut self, now: Instant) -> bool {
        if (self.value - self.target).abs() <= 0.001 {
            self.value = self.target;
            return false;
        }

        let elapsed = now.saturating_duration_since(self.started);
        let t = (elapsed.as_secs_f32() / self.duration.as_secs_f32()).clamp(0.0, 1.0);
        self.value = self.from + (self.target - self.from) * self.curve.sample(t);

        if t >= 1.0 {
            self.value = self.target;
            false
        } else {
            true
        }
    }
}

/// Conjunto de transições nomeadas do shell.
#[derive(Debug, Clone, Copy)]
pub struct UiAnimations {
    pub launcher: Tween,
    pub control_center: Tween,
    pub power_menu: Tween,
    pub menu_bar: Tween,
    pub dock_menu: Tween,
    /// 0 = dock escondida abaixo da borda, 1 = visível (auto-hide).
    pub dock_reveal: Tween,
    pub calendar: Tween,
    pub dialog: Tween,
    pub autoclick: Tween,
    pub battery: Tween,
    pub clipboard_history: Tween,
}

impl Default for UiAnimations {
    fn default() -> Self {
        Self {
            launcher: Tween::new(Duration::from_millis(210), Curve::Quint),
            control_center: Tween::new(Duration::from_millis(200), Curve::Back),
            power_menu: Tween::new(Duration::from_millis(180), Curve::Back),
            menu_bar: Tween::new(Duration::from_millis(165), Curve::Back),
            dock_menu: Tween::new(Duration::from_millis(155), Curve::Back),
            dock_reveal: Tween::new(Duration::from_millis(175), Curve::Quint),
            calendar: Tween::new(Duration::from_millis(185), Curve::Cubic),
            dialog: Tween::new(Duration::from_millis(195), Curve::Cubic),
            autoclick: Tween::new(Duration::from_millis(185), Curve::Cubic),
            battery: Tween::new(Duration::from_millis(185), Curve::Cubic),
            clipboard_history: Tween::new(Duration::from_millis(185), Curve::Cubic),
        }
    }
}

/// Superfícies com transição de abertura própria.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Launcher,
    ControlCenter,
    PowerMenu,
    MenuBar,
    DockMenu,
    Calendar,
    Dialog,
    AutoClick,
    Battery,
    ClipboardHistory,
}

impl UiAnimations {
    /// Reinicia a transição da superfície e a leva para 1. A superfície é
    /// desenhada no mesmo frame, então o primeiro valor visível é 0 (entrada).
    pub fn start(&mut self, surface: Surface) {
        let tween = match surface {
            Surface::Launcher => &mut self.launcher,
            Surface::ControlCenter => &mut self.control_center,
            Surface::PowerMenu => &mut self.power_menu,
            Surface::MenuBar => &mut self.menu_bar,
            Surface::DockMenu => &mut self.dock_menu,
            Surface::Calendar => &mut self.calendar,
            Surface::Dialog => &mut self.dialog,
            Surface::AutoClick => &mut self.autoclick,
            Surface::Battery => &mut self.battery,
            Surface::ClipboardHistory => &mut self.clipboard_history,
        };
        tween.reset(0.0);
        tween.set_target(1.0, Instant::now());
    }

    pub fn step(&mut self, now: Instant) -> bool {
        let a = self.launcher.step(now);
        let b = self.control_center.step(now);
        let c = self.power_menu.step(now);
        let d = self.menu_bar.step(now);
        let d2 = self.dock_menu.step(now);
        let d3 = self.dock_reveal.step(now);
        let e = self.calendar.step(now);
        let f = self.dialog.step(now);
        let g = self.autoclick.step(now);
        let h = self.battery.step(now);
        let i = self.clipboard_history.step(now);
        a || b || c || d || d2 || d3 || e || f || g || h || i
    }

    pub fn is_active(&self, now: Instant) -> bool {
        self.launcher.is_active(now)
            || self.control_center.is_active(now)
            || self.power_menu.is_active(now)
            || self.menu_bar.is_active(now)
            || self.dock_menu.is_active(now)
            || self.dock_reveal.is_active(now)
            || self.calendar.is_active(now)
            || self.dialog.is_active(now)
            || self.autoclick.is_active(now)
            || self.battery.is_active(now)
            || self.clipboard_history.is_active(now)
    }

    /// Transição do Launchpad ainda não assentou (inclui o frame final).
    pub fn launcher_pending(&self) -> bool {
        self.launcher.is_settling()
    }

    /// Transição de revelação da dock ainda não assentou.
    pub fn dock_reveal_pending(&self) -> bool {
        self.dock_reveal.is_settling()
    }

    /// Alguma transição de superfície de overlay ainda não assentou.
    pub fn overlay_pending(&self) -> bool {
        self.control_center.is_settling()
            || self.power_menu.is_settling()
            || self.menu_bar.is_settling()
            || self.dock_menu.is_settling()
            || self.calendar.is_settling()
            || self.dialog.is_settling()
            || self.autoclick.is_settling()
            || self.battery.is_settling()
            || self.clipboard_history.is_settling()
    }
}

#[cfg(test)]
mod tests {
    use super::{Curve, Tween};
    use std::time::{Duration, Instant};

    #[test]
    fn tween_reaches_target_and_stops() {
        let mut tween = Tween::new(Duration::from_millis(100), Curve::Cubic);
        let start = Instant::now();
        tween.set_target(1.0, start);
        assert!(tween.step(start));
        assert!(tween.step(start + Duration::from_millis(50)));
        assert!(!tween.step(start + Duration::from_millis(100)));
        assert_eq!(tween.value(), 1.0);
    }

    #[test]
    fn easing_stays_in_range_without_overshoot_curves() {
        for curve in [Curve::Cubic, Curve::Quint] {
            assert_eq!(curve.sample(0.0), 0.0);
            assert_eq!(curve.sample(1.0), 1.0);
            for step in 0..=20 {
                let value = curve.sample(step as f32 / 20.0);
                assert!((0.0..=1.0).contains(&value));
            }
        }
    }
}
