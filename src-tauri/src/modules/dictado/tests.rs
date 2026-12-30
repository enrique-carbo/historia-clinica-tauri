use super::engine::{render_words, validate_field, LinearResampler, SOAP_FIELDS};
use super::*;
use crate::error::{ERR_DICTADO_FIELD_INVALID, ERR_DICTADO_MODEL_MISSING};
use tinyasr::Word;

fn word(text: &str, join: bool) -> Word {
    Word {
        text: text.to_string(),
        start: 0.0,
        end: 0.0,
        join,
    }
}

#[test]
fn validate_field_acepta_solo_los_cuatro_campos_soap() {
    for field in SOAP_FIELDS {
        assert!(validate_field(field).is_ok(), "{}", field);
    }
    for bad in ["", "title", "diag", "subjetivo ", "Subjetivo", "plan_"] {
        let err = validate_field(bad).expect_err("campo inválido");
        assert_eq!(err.code, ERR_DICTADO_FIELD_INVALID);
    }
}

#[test]
fn render_words_respeta_join_y_espacios() {
    let words = [word("hola", false), word("mundo", false), word("!", true)];
    assert_eq!(render_words(words.iter()), "hola mundo!");
    assert_eq!(render_words(std::iter::empty()), "");
    let joined = [word("a", false), word("b", true), word("c", false)];
    assert_eq!(render_words(joined.iter()), "ab c");
}

#[test]
fn resampler_passthrough_a_16k() {
    let mut r = LinearResampler::new(16_000);
    let input = vec![0.25f32; 160];
    assert_eq!(r.process(&input), input);
    assert!(r.process(&[]).is_empty());
}

#[test]
fn resampler_48k_a_16k_conserva_duracion_y_valor() {
    let mut r = LinearResampler::new(48_000);
    let input = vec![0.5f32; 48_000];
    let out = r.process(&input);
    // 1 s a 48 kHz → 1 s a 16 kHz (16000 muestras, tolerancia ±1 por bordes).
    assert!((out.len() as i64 - 16_000).abs() <= 1, "len={}", out.len());
    assert!(out.iter().all(|s| (*s - 0.5).abs() < 1e-4));
}

#[test]
fn resampler_es_consistente_entre_bloques() {
    let whole = {
        let mut r = LinearResampler::new(44_100);
        r.process(&vec![0.3f32; 44_100]).len()
    };
    let mut r = LinearResampler::new(44_100);
    let mut chunks = 0usize;
    for _ in 0..10 {
        chunks += r.process(&vec![0.3f32; 4_410]).len();
    }
    assert!((whole as i64 - 16_000).abs() <= 2, "whole={}", whole);
    assert!((chunks as i64 - whole as i64).abs() <= 2, "chunks={} whole={}", chunks, whole);
}

#[test]
fn modulo_tiene_descriptor_y_no_persiste() {
    let module = DictadoModule;
    let d = module.descriptor();
    assert_eq!(d.id, MODULE_ID);
    assert_eq!(d.allowed_roles, vec![ActorRole::Profesional]);
    assert_eq!(d.scope, ModuleScope::Installation);
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory");
    module.migrate(&conn).expect("migrate no-op");
    // No creó tablas.
    let tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'",
            [],
            |row| row.get(0),
        )
        .expect("count");
    assert_eq!(tables, 0);
}

#[test]
fn state_sin_modelo_devuelve_error_estable() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = DictadoState::new(vec![dir.path().to_path_buf()]);
    let app = tauri::test::mock_app();
    let err = state
        .start(app.handle().clone(), "subjetivo")
        .expect_err("sin modelo");
    assert_eq!(err.code, ERR_DICTADO_MODEL_MISSING);
    assert!(!state.is_active());
    // stop/cancel son idempotentes sin sesión.
    state.stop();
    state.cancel();
    assert!(!state.is_active());
}

#[test]
fn state_rechaza_campo_invalido_antes_de_buscar_modelo() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = DictadoState::new(vec![dir.path().to_path_buf()]);
    let app = tauri::test::mock_app();
    let err = state
        .start(app.handle().clone(), "title")
        .expect_err("campo inválido");
    assert_eq!(err.code, ERR_DICTADO_FIELD_INVALID);
}
