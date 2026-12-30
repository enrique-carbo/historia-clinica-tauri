//! Motor de dictado: carga perezosa de tinyasr, captura de micrófono,
//! resampleo a 16 kHz, sesión de streaming en español y emisión de eventos.
//!
//! Una sola sesión activa a la vez. El modelo se carga una vez y se cachea
//! en RAM (~120 MiB); el audio vive solo en memoria y se descarta al
//! detener o cancelar. No hay DB ni persistencia de audio/transcripciones.

use super::capture;
use super::{LANGUAGE, MODEL_FILE, VAD_FILE};
use crate::error::{
    CommandError, ERR_DICTADO_ALREADY_ACTIVE, ERR_DICTADO_FIELD_INVALID,
    ERR_DICTADO_MICROPHONE, ERR_DICTADO_MODEL_LOAD, ERR_DICTADO_MODEL_MISSING,
};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Runtime};
use tinyasr::{Event, Files, Models, Options, Session, Word, SAMPLE_RATE};

pub const EVENT_PARTIAL: &str = "dictado:partial";
pub const EVENT_FINAL: &str = "dictado:final";
pub const EVENT_ERROR: &str = "dictado:error";

/// Campos SOAP habilitados para dictado (whitelist cerrada).
pub const SOAP_FIELDS: [&str; 4] = ["subjetivo", "objetivo", "evaluacion", "plan"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DictadoTextEvent {
    pub field: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DictadoErrorEvent {
    pub field: String,
    #[serde(flatten)]
    pub error: CommandError,
}

pub fn validate_field(field: &str) -> Result<(), CommandError> {
    if SOAP_FIELDS.contains(&field) {
        Ok(())
    } else {
        Err(CommandError::new(ERR_DICTADO_FIELD_INVALID))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Stop,
    Cancel,
}

struct Active {
    tx: Sender<Control>,
}

struct Inner {
    models: Option<Arc<Models>>,
    active: Option<Active>,
}

#[derive(Clone)]
pub struct DictadoState {
    inner: Arc<Mutex<Inner>>,
    model_dirs: Arc<Vec<PathBuf>>,
}

impl DictadoState {
    /// `model_dirs`: directorios candidatos en orden de prioridad donde buscar
    /// `en-es-it-pt.tzf` y `silero_vad.onnx` (env, resources, app data, dev).
    pub fn new(model_dirs: Vec<PathBuf>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                models: None,
                active: None,
            })),
            model_dirs: Arc::new(model_dirs),
        }
    }

    #[cfg(test)]
    pub fn is_active(&self) -> bool {
        self.inner
            .lock()
            .map(|inner| inner.active.is_some())
            .unwrap_or(false)
    }

    /// Valida el campo, verifica que el modelo esté en disco y arranca el hilo
    /// de captura/inferencia. Devuelve `Ok` y el trabajo sigue en background;
    /// los errores de carga/permisos se emiten como `dictado:error`.
    pub fn start<R: Runtime>(
        &self,
        app: AppHandle<R>,
        field: &str,
    ) -> Result<(), CommandError> {
        validate_field(field)?;
        let (asr_path, vad_path) = resolve_model_files(&self.model_dirs)?;

        let mut inner = self
            .inner
            .lock()
            .map_err(|_| CommandError::internal("Lock poisoned"))?;
        if inner.active.is_some() {
            return Err(CommandError::new(ERR_DICTADO_ALREADY_ACTIVE));
        }
        let (tx, rx) = mpsc::channel();
        inner.active = Some(Active { tx });
        drop(inner);

        let state = self.clone();
        let field = field.to_string();
        let spawned = std::thread::Builder::new()
            .name("fichio-dictado".into())
            .spawn(move || state.run_worker(app, field, rx, asr_path, vad_path));

        if let Err(err) = spawned {
            if let Ok(mut inner) = self.inner.lock() {
                inner.active = None;
            }
            return Err(CommandError::internal(format!(
                "No se pudo iniciar el hilo de dictado: {}",
                err
            )));
        }
        Ok(())
    }

    /// Pide cerrar la captura y emitir el texto final. Idempotente si no hay
    /// sesión activa.
    pub fn stop(&self) {
        self.send_control(Control::Stop);
    }

    /// Pide cancelar y descartar audio/transcripciones sin emitir texto.
    /// Idempotente si no hay sesión activa.
    pub fn cancel(&self) {
        self.send_control(Control::Cancel);
    }

    fn send_control(&self, control: Control) {
        let tx = self
            .inner
            .lock()
            .ok()
            .and_then(|inner| inner.active.as_ref().map(|active| active.tx.clone()));
        if let Some(tx) = tx {
            let _ = tx.send(control);
        }
    }

    fn clear_active(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.active = None;
        }
    }

    fn cached_models(&self) -> Option<Arc<Models>> {
        self.inner
            .lock()
            .ok()
            .and_then(|inner| inner.models.clone())
    }

    fn load_models(&self, asr_path: &Path, vad_path: &Path) -> Result<Arc<Models>, CommandError> {
        if let Some(models) = self.cached_models() {
            return Ok(models);
        }
        // tinyasr 0.1.0 (crates.io) toma los modelos como bytes; se leen en el
        // hilo de trabajo y se liberan al terminar la carga. El modelo queda
        // cacheado en RAM (~120 MiB) para las sesiones siguientes.
        let asr_bytes = std::fs::read(asr_path).map_err(|e| {
            CommandError::new(ERR_DICTADO_MODEL_LOAD)
                .with_param("detail", format!("leer modelo: {}", e))
        })?;
        let vad_bytes = std::fs::read(vad_path).map_err(|e| {
            CommandError::new(ERR_DICTADO_MODEL_LOAD)
                .with_param("detail", format!("leer VAD: {}", e))
        })?;
        let mut models = Models::load(Files {
            asr: &asr_bytes,
            vad: &vad_bytes,
        })
        .map_err(|e| CommandError::new(ERR_DICTADO_MODEL_LOAD).with_param("detail", e))?;
        if !models
            .langs()
            .iter()
            .any(|code| code.eq_ignore_ascii_case(LANGUAGE))
        {
            return Err(
                CommandError::new(ERR_DICTADO_MODEL_LOAD)
                    .with_param("detail", "el modelo no incluye español"),
            );
        }
        models.set_threads(2);
        let models = Arc::new(models);
        if let Ok(mut inner) = self.inner.lock() {
            match &inner.models {
                Some(existing) => return Ok(existing.clone()),
                None => inner.models = Some(models.clone()),
            }
        }
        Ok(models)
    }

    fn run_worker<R: Runtime>(
        &self,
        app: AppHandle<R>,
        field: String,
        control_rx: Receiver<Control>,
        asr_path: PathBuf,
        vad_path: PathBuf,
    ) {
        let outcome = self.run_session(&app, &field, &control_rx, &asr_path, &vad_path);
        // El estado activo se libera antes de emitir el evento terminal para
        // que un `dictado_start` disparado al recibir `final` no vea el lock.
        self.clear_active();
        match outcome {
            Outcome::Final(text) => {
                let _ = app.emit(
                    EVENT_FINAL,
                    DictadoTextEvent {
                        field,
                        text,
                    },
                );
            }
            Outcome::Error(error) => {
                let _ = app.emit(EVENT_ERROR, DictadoErrorEvent { field, error });
            }
            Outcome::Cancelled => {}
        }
    }

    fn run_session<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        field: &str,
        control_rx: &Receiver<Control>,
        asr_path: &Path,
        vad_path: &Path,
    ) -> Outcome {
        if control_requested(control_rx).is_some() {
            return Outcome::Cancelled;
        }

        let models = match self.load_models(asr_path, vad_path) {
            Ok(models) => models,
            Err(error) => return Outcome::Error(error),
        };
        if control_requested(control_rx).is_some() {
            return Outcome::Cancelled;
        }

        // Idioma fijo en v1: solo español (sin detección ni selector).
        // `low_cpu` espacia los re-decode en vivo (~2x más rápido medido en
        // i7-9700; el finish re-decoda con contexto completo igual).
        let options = Options {
            low_cpu: true,
            ..Options::default()
        };
        let mut session = Session::new(&models, &[LANGUAGE], options);

        let (audio_tx, audio_rx) = mpsc::channel::<Vec<f32>>();
        let capture = match capture::start_capture(audio_tx) {
            Ok(capture) => capture,
            Err(detail) => {
                return Outcome::Error(
                    CommandError::new(ERR_DICTADO_MICROPHONE).with_param("detail", detail),
                )
            }
        };
        let mut resampler = LinearResampler::new(capture.sample_rate);

        let mut committed: Vec<Word> = Vec::new();
        let mut partial: Vec<Word> = Vec::new();
        let mut last_emitted = String::new();

        loop {
            match control_requested(control_rx) {
                Some(Control::Cancel) => {
                    drop(capture);
                    return Outcome::Cancelled;
                }
                Some(Control::Stop) => {
                    drop(capture);
                    // Procesar lo que quedó encolado en el canal antes de
                    // cerrar: así no se pierde el final de la frase.
                    while let Ok(chunk) = audio_rx.try_recv() {
                        let pcm = resampler.process(&chunk);
                        if !pcm.is_empty() {
                            let events = session.push(&pcm);
                            apply_events(events, &mut committed, &mut partial);
                        }
                    }
                    let events = session.finish();
                    apply_events(events, &mut committed, &mut partial);
                    return Outcome::Final(render_words(committed.iter().chain(partial.iter())));
                }
                None => {}
            }

            match audio_rx.recv_timeout(Duration::from_millis(20)) {
                Ok(chunk) => {
                    let pcm = resampler.process(&chunk);
                    if !pcm.is_empty() {
                        let events = session.push(&pcm);
                        apply_events(events, &mut committed, &mut partial);
                        let text = render_words(committed.iter().chain(partial.iter()));
                        if text != last_emitted {
                            last_emitted = text.clone();
                            let _ = app.emit(
                                EVENT_PARTIAL,
                                DictadoTextEvent {
                                    field: field.to_string(),
                                    text,
                                },
                            );
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    drop(capture);
                    let events = session.finish();
                    apply_events(events, &mut committed, &mut partial);
                    return Outcome::Final(render_words(committed.iter().chain(partial.iter())));
                }
            }
        }
    }
}

enum Outcome {
    Final(String),
    Cancelled,
    Error(CommandError),
}

fn control_requested(control_rx: &Receiver<Control>) -> Option<Control> {
    match control_rx.try_recv() {
        Ok(control) => Some(control),
        Err(TryRecvError::Empty) => None,
        // El dueño del estado ya no existe (cierre): cancelar.
        Err(TryRecvError::Disconnected) => Some(Control::Cancel),
    }
}

fn apply_events(events: Vec<Event>, committed: &mut Vec<Word>, partial: &mut Vec<Word>) {
    for event in events {
        match event {
            Event::Commit(words) => {
                committed.extend(words);
                partial.clear();
            }
            Event::Replace(words) => {
                *committed = words;
                partial.clear();
            }
            Event::Partial { open, tail } => {
                partial.clear();
                partial.extend(open);
                partial.extend(tail);
            }
            Event::Language(_) | Event::Eou { .. } => {}
        }
    }
}

/// Une palabras respetando `join` (sin espacio previo) y separando con un
/// espacio el resto. Nunca agrega espacios al principio ni al final.
pub(crate) fn render_words<'a>(words: impl Iterator<Item = &'a Word>) -> String {
    let mut out = String::new();
    for word in words {
        if word.text.is_empty() {
            continue;
        }
        if !out.is_empty() && !word.join {
            out.push(' ');
        }
        out.push_str(&word.text);
    }
    out
}

/// Resampler lineal con estado entre bloques: entrada mono a la frecuencia
/// nativa del micrófono, salida 16 kHz (la que exige tinyasr). Para 16 kHz
/// es passthrough.
pub(crate) struct LinearResampler {
    ratio: f64,
    pos: f64,
    tail: Vec<f32>,
    passthrough: bool,
}

impl LinearResampler {
    pub(crate) fn new(input_rate: u32) -> Self {
        Self {
            ratio: input_rate as f64 / SAMPLE_RATE as f64,
            pos: 0.0,
            tail: Vec::new(),
            passthrough: input_rate == SAMPLE_RATE,
        }
    }

    pub(crate) fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if input.is_empty() {
            return Vec::new();
        }
        if self.passthrough {
            return input.to_vec();
        }

        let mut buf = Vec::with_capacity(self.tail.len() + input.len());
        buf.extend_from_slice(&self.tail);
        buf.extend_from_slice(input);

        let mut out = Vec::with_capacity((buf.len() as f64 / self.ratio).ceil() as usize + 1);
        while self.pos + 1.0 < buf.len() as f64 {
            let idx = self.pos.floor() as usize;
            let frac = (self.pos - idx as f64) as f32;
            let a = buf[idx];
            let b = buf[idx + 1];
            out.push(a + (b - a) * frac);
            self.pos += self.ratio;
        }

        let consumed = (self.pos.floor() as usize).min(buf.len());
        self.tail.clear();
        self.tail.extend_from_slice(&buf[consumed..]);
        self.pos -= consumed as f64;
        out
    }
}

fn resolve_model_files(dirs: &[PathBuf]) -> Result<(PathBuf, PathBuf), CommandError> {
    for dir in dirs {
        let asr = dir.join(MODEL_FILE);
        let vad = dir.join(VAD_FILE);
        if asr.is_file() && vad.is_file() {
            return Ok((asr, vad));
        }
    }
    Err(CommandError::new(ERR_DICTADO_MODEL_MISSING))
}
