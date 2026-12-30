//! Captura de micrófono con `cpal` para el módulo de dictado.
//!
//! El callback del stream convierte cada buffer al formato nativo del
//! dispositivo a **mono `f32`** y lo manda por un canal al hilo de trabajo
//! (que resamplea a 16 kHz e infiere con tinyasr). El audio nunca se escribe
//! a disco; vive solo en estos buffers en RAM y se descarta al soltarlos.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};
use std::sync::mpsc::Sender;

/// Stream de captura abierto. Al dropearlo se cierra el micrófono.
pub struct CaptureStream {
    _stream: cpal::Stream,
    pub sample_rate: u32,
}

/// Abre el micrófono por defecto y empieza a emitir bloques mono `f32` a la
/// frecuencia nativa del dispositivo. Devuelve error técnico (sin PHI) si no
/// hay dispositivo, no hay permisos o el formato no está soportado.
pub fn start_capture(tx: Sender<Vec<f32>>) -> Result<CaptureStream, String> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| "no hay micrófono disponible".to_string())?;
    let supported = device
        .default_input_config()
        .map_err(|e| format!("configuración de entrada: {}", e))?;

    let sample_format = supported.sample_format();
    let channels = supported.channels() as usize;
    let sample_rate = supported.sample_rate();
    let config: StreamConfig = supported.config();

    let stream = match sample_format {
        SampleFormat::F32 => build_stream::<f32>(&device, config, channels, tx),
        SampleFormat::I16 => build_stream::<i16>(&device, config, channels, tx),
        SampleFormat::I32 => build_stream::<i32>(&device, config, channels, tx),
        SampleFormat::U16 => build_stream::<u16>(&device, config, channels, tx),
        SampleFormat::I8 => build_stream::<i8>(&device, config, channels, tx),
        SampleFormat::U8 => build_stream::<u8>(&device, config, channels, tx),
        other => Err(format!("formato de audio no soportado: {:?}", other)),
    }?;

    stream
        .play()
        .map_err(|e| format!("iniciar captura: {}", e))?;

    Ok(CaptureStream {
        _stream: stream,
        sample_rate,
    })
}

fn build_stream<T>(
    device: &cpal::Device,
    config: StreamConfig,
    channels: usize,
    tx: Sender<Vec<f32>>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let channels = channels.max(1);
    device
        .build_input_stream::<T, _, _>(
            config,
            move |data: &[T], _info| {
                if data.is_empty() {
                    return;
                }
                let mut mono = Vec::with_capacity(data.len() / channels);
                for frame in data.chunks_exact(channels) {
                    let mut sum = 0.0f32;
                    for sample in frame {
                        sum += sample.to_sample::<f32>();
                    }
                    mono.push(sum / channels as f32);
                }
                // Si el receptor ya no está (dictado terminado), se descarta.
                let _ = tx.send(mono);
            },
            move |err| {
                // Error técnico del stream (dispositivo desconectado, etc.).
                // Sin audio ni transcripción en logs.
                eprintln!("[dictado] error de captura: {}", err);
            },
            None,
        )
        .map_err(|e| format!("abrir micrófono: {}", e))
}
