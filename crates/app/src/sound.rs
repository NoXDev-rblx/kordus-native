//! Sound effects, matching the web client's `SFX` table: the same `.opus`
//! files from `/static/audio/` (downloaded at runtime and cached, like the
//! other site assets), the same base pitch and random pitch variance, and the
//! same "incoming" category that the *Incoming message sounds* setting mutes.
//!
//! Playback runs on its own thread, which owns the audio device. Like the web
//! client's `playbackRate` with `preservesPitch = false`, speed and pitch
//! change together.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;

use kordus_api::BASE_URL;
use rand::Rng;
use tracing::{debug, warn};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sfx {
    Command,
    Receive,
    Send,
    Announce,
    Switch,
    Ping,
    GambleSuccess,
    GambleFail,
    TowerFall,
    Click,
}

/// One sound variant: file, base pitch, pitch variance.
type Variant = (&'static str, f32, f32);

impl Sfx {
    fn variants(self) -> &'static [Variant] {
        match self {
            Sfx::Command => &[("command_sent_received.opus", 0.95, 0.04)],
            Sfx::Receive => &[("command_sent_received.opus", 1.05, 0.04)],
            Sfx::Send => &[("command_sent_received.opus", 1.2, 0.04)],
            Sfx::Announce => &[("announcement_received2.opus", 1.0, 0.1)],
            Sfx::Switch => &[
                ("channel_switch_0.opus", 1.0, 0.1),
                ("channel_switch_1.opus", 1.0, 0.1),
                ("channel_switch_2.opus", 1.0, 0.1),
                ("channel_switch_3.opus", 1.0, 0.1),
                ("channel_switch_4.opus", 1.0, 0.1),
            ],
            Sfx::Ping => &[("client_pinged.opus", 1.0, 0.1)],
            Sfx::GambleSuccess => &[("gamble_success.opus", 1.0, 0.0)],
            Sfx::GambleFail => &[("gamble_fail.opus", 1.0, 0.0)],
            Sfx::TowerFall => &[("tower_fall.opus", 1.0, 0.0)],
            Sfx::Click => &[("ui_press.opus", 1.0, 0.1)],
        }
    }

    /// Web `SFX_INC`: sounds for things other people did.
    pub fn incoming(self) -> bool {
        matches!(self, Sfx::Announce | Sfx::Receive | Sfx::Ping | Sfx::GambleSuccess | Sfx::GambleFail | Sfx::TowerFall)
    }

    const ALL: [Sfx; 10] = [
        Sfx::Command,
        Sfx::Receive,
        Sfx::Send,
        Sfx::Announce,
        Sfx::Switch,
        Sfx::Ping,
        Sfx::GambleSuccess,
        Sfx::GambleFail,
        Sfx::TowerFall,
        Sfx::Click,
    ];
}

struct Clip {
    pcm: Arc<Vec<f32>>,
    channels: u16,
}

enum Cmd {
    Loaded(&'static str, Clip),
    Play { file: &'static str, speed: f32, volume: f32 },
}

/// Handle to the audio thread. Cheap to clone.
#[derive(Clone)]
pub struct Player {
    tx: mpsc::Sender<Cmd>,
}

const RATE: u32 = 48_000;

impl Player {
    /// Starts the audio thread. The returned future downloads/decodes the
    /// sounds; run it on the async executor.
    pub fn start(client: reqwest::Client, cache: PathBuf) -> (Self, impl std::future::Future<Output = ()> + Send + 'static) {
        let (tx, rx) = mpsc::channel::<Cmd>();
        let spawned = std::thread::Builder::new().name("kordus-audio".into()).spawn(move || audio_thread(rx));
        if let Err(e) = spawned {
            warn!(error = %e, "audio thread unavailable");
        }
        let loader = tx.clone();
        let load = async move {
            let _ = tokio::fs::create_dir_all(&cache).await;
            let mut files: Vec<&'static str> = Sfx::ALL.iter().flat_map(|s| s.variants().iter().map(|v| v.0)).collect();
            files.sort_unstable();
            files.dedup();
            for file in files {
                let path = cache.join(file);
                let bytes = match tokio::fs::read(&path).await {
                    Ok(b) if !b.is_empty() => b,
                    _ => match kordus_api::http::fetch_bytes(&client, &format!("{BASE_URL}/static/audio/{file}")).await {
                        Ok(b) => {
                            let _ = tokio::fs::write(&path, &b).await;
                            b
                        }
                        Err(e) => {
                            debug!(file, error = %e, "sound unavailable");
                            continue;
                        }
                    },
                };
                match tokio::task::spawn_blocking(move || decode(&bytes)).await {
                    Ok(Ok((pcm, channels))) => {
                        let _ = loader.send(Cmd::Loaded(file, Clip { pcm: Arc::new(pcm), channels }));
                    }
                    Ok(Err(e)) => warn!(file, error = %e, "could not decode sound"),
                    Err(_) => {}
                }
            }
        };
        (Self { tx }, load)
    }

    /// Plays a random variant of `sfx` at `volume` (0–100, the web `sfxvol`).
    pub fn play(&self, sfx: Sfx, volume: u8) {
        let variants = sfx.variants();
        let mut rng = rand::rng();
        let (file, pitch, var) = variants[rng.random_range(0..variants.len())];
        let speed = pitch + (rng.random::<f32>() * 2.0 - 1.0) * var;
        let _ = self.tx.send(Cmd::Play { file, speed, volume: volume.min(100) as f32 / 100.0 });
    }
}

fn audio_thread(rx: mpsc::Receiver<Cmd>) {
    use rodio::Source;
    let mut clips: HashMap<&'static str, Clip> = HashMap::new();
    // Opened on first use, so a machine without audio output never touches it.
    let mut stream: Option<rodio::OutputStream> = None;
    let mut failed = false;
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::Loaded(name, clip) => {
                clips.insert(name, clip);
            }
            Cmd::Play { file, speed, volume } => {
                let Some(clip) = clips.get(file) else { continue };
                if stream.is_none() && !failed {
                    match rodio::OutputStreamBuilder::open_default_stream() {
                        Ok(mut s) => {
                            s.log_on_drop(false);
                            stream = Some(s);
                        }
                        Err(e) => {
                            warn!(error = %e, "no audio output; sounds disabled");
                            failed = true;
                        }
                    }
                }
                if let Some(s) = &stream {
                    let src = rodio::buffer::SamplesBuffer::new(clip.channels, RATE, clip.pcm.as_slice().to_vec())
                        .speed(speed)
                        .amplify(volume);
                    s.mixer().add(src);
                }
            }
        }
    }
}

/// Decodes an Ogg Opus file to interleaved f32 at 48 kHz.
pub fn decode(bytes: &[u8]) -> Result<(Vec<f32>, u16), String> {
    use opus_pure::{OggOpusReader, Trim, MAX_PACKET_SAMPLES};
    let mut reader = OggOpusReader::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let channels = reader.head().channel_count as usize;
    let mut decoder = reader.head().decoder(RATE as i32).map_err(|e| e.to_string())?;
    let mut trim = Trim::new(reader.head(), RATE as i32, channels).map_err(|e| e.to_string())?;
    let mut block = vec![0.0f32; MAX_PACKET_SAMPLES * channels];
    let mut pcm = Vec::new();
    for packet in reader.packets() {
        let packet = packet.map_err(|e| e.to_string())?;
        let n = decoder.decode(&packet.data, MAX_PACKET_SAMPLES, &mut block).map_err(|e| e.to_string())?;
        pcm.extend_from_slice(trim.keep(&packet, &block[..n * channels]));
    }
    Ok((pcm, channels as u16))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incoming_matches_web_sfx_inc() {
        let inc: Vec<Sfx> = Sfx::ALL.iter().copied().filter(|s| s.incoming()).collect();
        assert_eq!(inc, vec![Sfx::Receive, Sfx::Announce, Sfx::Ping, Sfx::GambleSuccess, Sfx::GambleFail, Sfx::TowerFall]);
    }

    #[test]
    fn decodes_an_opus_file() {
        // Encode a short tone with the same crate, then decode it.
        use opus_pure::{Application, OggOpusWriter, OpusEncoder, OpusHead};
        let mut enc = OpusEncoder::new(48_000, 1, Application::Audio).unwrap();
        let head = OpusHead::for_encoder(&enc, 48_000);
        let mut w = OggOpusWriter::new(Vec::new(), head).unwrap();
        let frame: Vec<f32> = (0..960).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
        let mut out = vec![0u8; 4000];
        for _ in 0..10 {
            let n = enc.encode(&frame, 960, &mut out).unwrap();
            w.write_packet(&out[..n]).unwrap();
        }
        let bytes = w.finish().unwrap();
        let (pcm, ch) = decode(&bytes).unwrap();
        assert_eq!(ch, 1);
        assert!(pcm.len() > 8000, "{}", pcm.len());
    }
}
