//! Throttle de intentos de login.
//!
//! Es una defensa local contra fuerza bruta en la pantalla de acceso: tras
//! 5 fallos consecutivos se bloquea 30 s; cada fallo extra duplica la espera
//! hasta 15 min. El estado vive en RAM a propósito (no se persiste): un
//! atacante con acceso al disco puede atacar la DB offline, y persistir el
//! contador solo agregaría un archivo más que puede borrar. El objetivo es
//! frenar el tecleo manual y los scripts contra la app abierta.
use std::collections::HashMap;
use std::time::{Duration, Instant};

const MAX_FREE_FAILURES: u32 = 5;
const BASE_BLOCK: Duration = Duration::from_secs(30);
const MAX_BLOCK: Duration = Duration::from_secs(15 * 60);
const ATTEMPT_TTL: Duration = Duration::from_secs(60 * 60);
const MAX_ENTRIES: usize = 1024;

#[derive(Debug)]
struct Attempt {
    failures: u32,
    blocked_until: Option<Instant>,
    last_failure: Instant,
}

#[derive(Debug, Default)]
pub struct LoginThrottle {
    attempts: HashMap<String, Attempt>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ThrottleStatus {
    Allowed,
    Blocked { retry_after: Duration },
}

impl LoginThrottle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Clave normalizada: `trim` + minúsculas y acotada, para que variantes
    /// de mayúsculas/espacios no salteen el contador ni inflen la memoria.
    pub fn key(username: &str) -> String {
        let mut key = username.trim().to_lowercase();
        key.truncate(256);
        key
    }

    pub fn check(&mut self, key: &str, now: Instant) -> ThrottleStatus {
        self.prune(now);
        match self.attempts.get(key).and_then(|attempt| attempt.blocked_until) {
            Some(until) if until > now => ThrottleStatus::Blocked {
                retry_after: until.duration_since(now),
            },
            _ => ThrottleStatus::Allowed,
        }
    }

    /// Registra un fallo. Devuelve la espera si este fallo abrió (o extendió)
    /// un bloqueo; `None` mientras esté por debajo del umbral.
    pub fn record_failure(&mut self, key: &str, now: Instant) -> Option<Duration> {
        self.prune(now);
        self.make_room(key);

        let attempt = self.attempts.entry(key.to_string()).or_insert_with(|| Attempt {
            failures: 0,
            blocked_until: None,
            last_failure: now,
        });
        attempt.failures = attempt.failures.saturating_add(1);
        attempt.last_failure = now;

        if attempt.failures < MAX_FREE_FAILURES {
            attempt.blocked_until = None;
            return None;
        }

        let exponent = attempt
            .failures
            .saturating_sub(MAX_FREE_FAILURES)
            .min(5);
        let seconds = BASE_BLOCK
            .as_secs()
            .saturating_mul(1u64 << exponent)
            .min(MAX_BLOCK.as_secs());
        let delay = Duration::from_secs(seconds);
        attempt.blocked_until = Some(now + delay);
        Some(delay)
    }

    pub fn record_success(&mut self, key: &str) {
        self.attempts.remove(key);
    }

    fn prune(&mut self, now: Instant) {
        self.attempts.retain(|_, attempt| {
            attempt
                .blocked_until
                .map(|until| until > now)
                .unwrap_or(false)
                || now
                    .checked_duration_since(attempt.last_failure)
                    .unwrap_or_default()
                    < ATTEMPT_TTL
        });
    }

    fn make_room(&mut self, key: &str) {
        if self.attempts.len() < MAX_ENTRIES || self.attempts.contains_key(key) {
            return;
        }
        // Si el mapa creció por usernames inventados, se libera el intento
        // más viejo. No es camino caliente: solo ocurre bajo abuso.
        if let Some(oldest) = self
            .attempts
            .iter()
            .min_by_key(|(_, attempt)| attempt.last_failure)
            .map(|(key, _)| key.clone())
        {
            self.attempts.remove(&oldest);
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.attempts.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> Instant {
        Instant::now()
    }

    #[test]
    fn normaliza_la_clave() {
        assert_eq!(LoginThrottle::key("  Admin  "), "admin");
        let long = "x".repeat(1000);
        assert_eq!(LoginThrottle::key(&long).len(), 256);
    }

    #[test]
    fn permite_hasta_cuatro_fallos() {
        let mut throttle = LoginThrottle::new();
        let t = now();
        for _ in 0..4 {
            assert!(throttle.record_failure("admin", t).is_none());
            assert_eq!(throttle.check("admin", t), ThrottleStatus::Allowed);
        }
    }

    #[test]
    fn bloquea_al_quinto_fallo_y_crece_el_backoff() {
        let mut throttle = LoginThrottle::new();
        let t = now();
        for _ in 0..5 {
            throttle.record_failure("admin", t);
        }

        // Recién pasado el bloqueo de 30 s se vuelve a permitir.
        match throttle.check("admin", t) {
            ThrottleStatus::Blocked { retry_after } => {
                assert!(retry_after <= Duration::from_secs(30));
            }
            other => panic!("esperaba bloqueo, got {:?}", other),
        }
        assert_eq!(
            throttle.check("admin", t + Duration::from_secs(31)),
            ThrottleStatus::Allowed
        );

        // Sexto fallo: 60 s.
        let t2 = t + Duration::from_secs(31);
        assert_eq!(
            throttle.record_failure("admin", t2),
            Some(Duration::from_secs(60))
        );
        assert!(matches!(
            throttle.check("admin", t2),
            ThrottleStatus::Blocked { .. }
        ));
    }

    #[test]
    fn el_exito_resetea_el_contador() {
        let mut throttle = LoginThrottle::new();
        let t = now();
        for _ in 0..4 {
            throttle.record_failure("admin", t);
        }
        throttle.record_success("admin");
        assert_eq!(throttle.len(), 0);
        assert_eq!(throttle.check("admin", t), ThrottleStatus::Allowed);
    }

    #[test]
    fn purga_entradas_viejas() {
        let mut throttle = LoginThrottle::new();
        let t = now();
        throttle.record_failure("viejo", t);
        assert_eq!(throttle.len(), 1);
        throttle.check("otro", t + ATTEMPT_TTL + Duration::from_secs(1));
        assert_eq!(throttle.len(), 0);
    }

    #[test]
    fn no_crece_sin_limite_con_usuarios_inventados() {
        let mut throttle = LoginThrottle::new();
        let t = now();
        for i in 0..MAX_ENTRIES + 10 {
            throttle.record_failure(&format!("user-{}", i), t);
        }
        assert_eq!(throttle.len(), MAX_ENTRIES);
    }
}
