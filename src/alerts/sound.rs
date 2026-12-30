//! The sounds: a few of our own, made here from sines, or a file, the
//! user's or one that's installed (see `installed`). EVE's are CCP's and Rift's come from others, so neither is used.
//!
//! PipeWire's `pw-play` plays them, or `paplay` where it isn't: with
//! neither there's no sound, said once in the log.

use super::rules::{BuiltIn, Sound};
use futures::channel::oneshot;
use std::f32::consts::TAU;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const RATE: u32 = 44_100;
/// A file is cut short after this: an alert isn't a song.
const LONGEST: Duration = Duration::from_secs(15);
/// Sounds playing at once, at most.
const AT_ONCE: usize = 3;

static PLAYING: AtomicUsize = AtomicUsize::new(0);
/// How many were tried: the last one is heard, not those before it.
static TRIED: AtomicUsize = AtomicUsize::new(0);

/// Which sound warns of a tackle: it stops once another does, or its card is
/// closed.
static WARNED: AtomicUsize = AtomicUsize::new(0);

/// Which sound of good news plays: it stops for an alert's.
static GOOD: AtomicUsize = AtomicUsize::new(0);
/// When an alert's last began.
static SOUNDED: Mutex<Option<Instant>> = Mutex::new(None);
/// For how long after that good news is silent: the bad news is never
/// covered.
const SILENT: Duration = Duration::from_secs(5);

/// Those of which only the last one plays, and which it is.
#[derive(Clone, Copy)]
struct Turn(&'static AtomicUsize, usize);

impl Turn {
    fn next(of: &'static AtomicUsize) -> Turn {
        Turn(of, of.fetch_add(1, Ordering::Relaxed) + 1)
    }

    fn is_over(self) -> bool {
        self.0.load(Ordering::Relaxed) != self.1
    }
}

/// Play `sound` at `volume`, 0 to 100, without waiting for it. What's
/// returned says why it couldn't be played, if so.
pub fn play(sound: &Sound, volume: u8) -> oneshot::Receiver<String> {
    sounds();
    start(vec![(sound.clone(), volume)], None)
}

/// [`play`] for the user to hear what it's like, until the next one.
pub fn try_out(sound: &Sound, volume: u8) -> oneshot::Receiver<String> {
    start(vec![(sound.clone(), volume)], Some(Turn::next(&TRIED)))
}

/// [`play`] for a tackle, until [`hush_warning`]: the first of `from` that can
/// be played.
pub fn warn(from: Vec<(Sound, u8)>) -> oneshot::Receiver<String> {
    sounds();
    start(from, Some(Turn::next(&WARNED)))
}

/// An alert's begins.
fn sounds() {
    Turn::next(&GOOD);
    if let Ok(mut at) = SOUNDED.lock() {
        *at = Some(Instant::now());
    }
}

/// [`play`] for good news, unless an alert's played a moment ago.
pub fn play_good(sound: &Sound, volume: u8) -> oneshot::Receiver<String> {
    let last = SOUNDED.lock().map_or(None, |at| *at);
    if is_silent(last, Instant::now()) {
        return oneshot::channel().1;
    }
    start(vec![(sound.clone(), volume)], Some(Turn::next(&GOOD)))
}

fn is_silent(last: Option<Instant>, now: Instant) -> bool {
    last.is_some_and(|last| now.saturating_duration_since(last) < SILENT)
}

pub fn hush_warning() {
    Turn::next(&WARNED);
}

/// Stop the one tried out.
pub fn hush() {
    TRIED.fetch_add(1, Ordering::Relaxed);
}

/// `play` one of `sounds` after the other, until one could be. Why each of
/// those before it couldn't.
fn first_of<S>(
    sounds: Vec<S>,
    mut play: impl FnMut(&S) -> std::io::Result<()>,
) -> Vec<(S, std::io::Error)> {
    let mut failed = Vec::new();
    for sound in sounds {
        match play(&sound) {
            Ok(()) => break,
            Err(e) => failed.push((sound, e)),
        }
    }
    failed
}

/// Those that aren't at volume 0: they don't stand in for one that's heard.
fn heard(mut sounds: Vec<(Sound, u8)>) -> Vec<(Sound, u8)> {
    sounds.retain(|(_, volume)| *volume > 0);
    sounds
}

/// The first of `sounds` that can be played. `turn`: it stops once that's over.
fn start(sounds: Vec<(Sound, u8)>, turn: Option<Turn>) -> oneshot::Receiver<String> {
    let (problem, receiver) = oneshot::channel();
    // Not from a unit test: the developer would hear it.
    let sounds = heard(sounds);
    if cfg!(test) || sounds.is_empty() {
        return receiver;
    }
    // One that has its turn replaces another, and has to be heard.
    if PLAYING.fetch_add(1, Ordering::Relaxed) >= AT_ONCE && turn.is_none() {
        PLAYING.fetch_sub(1, Ordering::Relaxed);
        return receiver;
    }
    let play = move || {
        let mut problem = Some(problem);
        for ((sound, _), e) in first_of(sounds, |(sound, volume)| match sound {
            Sound::BuiltIn(b) => file_of(*b).and_then(|path| play_file(&path, *volume, turn)),
            Sound::File(path) => play_file(path, *volume, turn),
        }) {
            // One without a player would say so at each alert.
            static SAID: AtomicBool = AtomicBool::new(false);
            if e.kind() != ErrorKind::Unsupported || !SAID.swap(true, Ordering::Relaxed) {
                eprintln!("Alerts: couldn't play {}: {e}", sound.name());
            }
            // The one that was asked for.
            if let Some(problem) = problem.take() {
                let _ = problem.send(format!("Couldn't play {}: {e}.", sound.name()));
            }
        }
        PLAYING.fetch_sub(1, Ordering::Relaxed);
    };
    let spawned = std::thread::Builder::new().name("sound".into()).spawn(play);
    if let Err(e) = spawned {
        PLAYING.fetch_sub(1, Ordering::Relaxed);
        eprintln!("Alerts: couldn't play a sound: {e}");
    }
    receiver
}

/// How the players are asked: no shell, and nothing in `path` can be
/// taken for an option.
fn players(path: &Path, volume: u8) -> [Command; 2] {
    // Half of it sounds half as loud.
    let loud = f32::from(volume.min(100)) / 100.;
    let linear = loud.powi(3);
    let mut pipewire = Command::new("pw-play");
    pipewire.args([
        "--media-role=Notification",
        &format!("--volume={linear:.4}"),
    ]);
    let mut pulse = Command::new("paplay");
    pulse.args(["--client-name=Dopamisk", "--property=media.role=event"]);
    // Its scale is in steps of loudness already.
    pulse.arg(format!("--volume={}", (loud * 65_536.) as u32));
    [pipewire, pulse].map(|mut player| {
        player.arg("--").arg(path);
        player.stdin(Stdio::null()).stdout(Stdio::null());
        player.stderr(Stdio::null());
        player
    })
}

fn play_file(path: &Path, volume: u8, turn: Option<Turn>) -> std::io::Result<()> {
    if !path.is_absolute() {
        return Err(std::io::Error::new(
            ErrorKind::InvalidInput,
            "its whole path is needed, from /",
        ));
    }
    std::fs::metadata(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => {
            let says = format!("there's no file at {}", path.display());
            std::io::Error::new(ErrorKind::NotFound, says)
        }
        _ => e,
    })?;
    for mut player in players(path, volume) {
        match player.spawn() {
            Ok(child) => match wait(child, turn) {
                Ok(true) => return Ok(()),
                // It may not reach the server, or not know the format.
                Ok(false) => continue,
                Err(e) => return Err(e),
            },
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        ErrorKind::Unsupported,
        "pw-play (PipeWire) and paplay are missing, or can't read it",
    ))
}

/// Whether it ended well, or was playing for long enough.
fn wait(mut player: Child, turn: Option<Turn>) -> std::io::Result<bool> {
    let start = Instant::now();
    loop {
        if let Some(status) = player.try_wait()? {
            return Ok(status.success());
        }
        let replaced = turn.is_some_and(Turn::is_over);
        if replaced || start.elapsed() >= LONGEST {
            player.kill()?;
            player.wait()?;
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Where a sound of ours is, written there if it isn't yet.
fn file_of(sound: BuiltIn) -> std::io::Result<PathBuf> {
    let dir = dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("dopamisk/sounds");
    let path = dir.join(format!("{}.wav", sound.label().to_lowercase()));
    let wav = wav(&samples(sound));
    if std::fs::read(&path).is_ok_and(|there| there == wav) {
        return Ok(path);
    }
    std::fs::create_dir_all(&dir)?;
    // Whole at once: another alert may be about to play it.
    let half = path.with_extension(format!("{}.part", std::process::id()));
    std::fs::write(&half, wav)?;
    std::fs::rename(&half, &path)?;
    Ok(path)
}

/// A tone that comes at once and fades.
struct Tone {
    /// In seconds.
    at: f32,
    lasts: f32,
    /// In Hz; it slides from one to the other.
    from: f32,
    to: f32,
    loud: f32,
    /// How loud its multiples are: the more, the sharper it sounds.
    overtones: &'static [(f32, f32)],
    /// Whether it fades from the start, as a bell, or only at its end.
    rings: bool,
    /// Until it's as loud as that, in seconds: the longer, the softer.
    swells: f32,
    /// How far its pitch sways, as through water.
    sways: f32,
}

/// How often it sways, in Hz.
const SWAY: f32 = 9.;

/// Right away, but without a click.
const AT_ONCE_LOUD: f32 = 0.004;

const SOFT: &[(f32, f32)] = &[(2., 0.15)];
const ROUND: &[(f32, f32)] = &[(2., 0.1)];
const SHARP: &[(f32, f32)] = &[(2., 0.4), (3., 0.35), (5., 0.15)];
/// Two of nearly the same height, that beat slowly.
const DOUBLED: &[(f32, f32)] = &[(1.006, 0.7), (2.01, 0.12)];
/// A glass's own overtones aren't multiples.
const GLASS: &[(f32, f32)] = &[(2.32, 0.35), (4.25, 0.16)];
const METAL: &[(f32, f32)] = &[(2.0, 0.5), (2.76, 0.35), (5.4, 0.15)];

fn tones(sound: BuiltIn) -> Vec<Tone> {
    let ring = |at, lasts, hz, loud, overtones| Tone {
        at,
        lasts,
        from: hz,
        to: hz,
        loud,
        overtones,
        rings: true,
        swells: AT_ONCE_LOUD,
        sways: 0.,
    };
    let beep = |at, lasts, from, to| Tone {
        at,
        lasts,
        from,
        to,
        loud: 0.9,
        overtones: SHARP,
        rings: false,
        swells: AT_ONCE_LOUD,
        sways: 0.,
    };
    match sound {
        BuiltIn::Ping => vec![ring(0., 0.35, 1175., 0.8, SOFT)],
        // It cracks twice, then rings.
        BuiltIn::Crystal => vec![
            Tone {
                to: 2400.,
                swells: 0.001,
                ..ring(0., 0.045, 3700., 0.8, GLASS)
            },
            Tone {
                to: 2100.,
                swells: 0.001,
                ..ring(0.035, 0.05, 3100., 0.6, GLASS)
            },
            ring(0.08, 0.48, 1397., 0.75, GLASS),
        ],
        BuiltIn::Chime => vec![
            ring(0., 0.5, 659., 0.7, SOFT),
            ring(0.14, 0.7, 988., 0.7, SOFT),
        ],
        BuiltIn::Rise => [
            ring(0., 0.8, 440., 0.7, DOUBLED),
            ring(0.2, 1., 659.3, 0.7, DOUBLED),
        ]
        .map(|tone| Tone {
            swells: 0.03,
            ..tone
        })
        .into(),
        BuiltIn::Bell => vec![ring(0., 1.6, 523., 0.9, METAL)],
        BuiltIn::Pulse => (0..3)
            .map(|i| ring(i as f32 * 0.16, 0.15, 440., 0.9, SHARP))
            .collect(),
        BuiltIn::Warning => (0..4)
            .map(|i| {
                let hz = if i % 2 == 0 { 784. } else { 587. };
                beep(i as f32 * 0.18, 0.16, hz, hz)
            })
            .collect(),
        BuiltIn::Alarm => (0..5)
            .map(|i| beep(i as f32 * 0.3, 0.27, 620., 1240.))
            .collect(),
        BuiltIn::TwoNotes => [
            ring(0., 0.28, 523.3, 0.8, ROUND),
            ring(0.13, 0.31, 659.3, 0.8, ROUND),
        ]
        .map(|tone| Tone {
            swells: 0.022,
            sways: 0.25,
            ..tone
        })
        .into(),
        BuiltIn::SoftChime => [
            ring(0., 0.29, 659., 0.7, SOFT),
            ring(0.055, 0.29, 988., 0.7, SOFT),
        ]
        .map(|tone| Tone {
            swells: 0.01,
            ..tone
        })
        .into(),
    }
}

/// When it comes again after itself, in seconds, and how loud.
fn echoes(sound: BuiltIn) -> &'static [(f32, f32)] {
    match sound {
        BuiltIn::Rise => &[(0.11, 0.3), (0.23, 0.16), (0.37, 0.08)],
        _ => &[],
    }
}

/// Above which height, in Hz, it's muffled.
fn muffled(sound: BuiltIn) -> Option<f32> {
    match sound {
        BuiltIn::TwoNotes => Some(1100.),
        BuiltIn::SoftChime => Some(900.),
        _ => None,
    }
}

/// How loud its loudest moment is: those for good news are far quieter.
fn peak(sound: BuiltIn) -> f32 {
    match sound {
        BuiltIn::TwoNotes => 0.23,
        BuiltIn::SoftChime => 0.29,
        _ => 0.8,
    }
}

/// One channel, -1 to 1.
fn samples(sound: BuiltIn) -> Vec<f32> {
    let tones = tones(sound);
    let end = tones.iter().map(|t| t.at + t.lasts).fold(0., f32::max);
    let mut out = vec![0.; (end * RATE as f32) as usize + 1];
    for tone in &tones {
        let start = (tone.at * RATE as f32) as usize;
        let count = (tone.lasts * RATE as f32) as usize;
        let mut turned = 0.;
        for (i, sample) in out[start..].iter_mut().take(count).enumerate() {
            let (t, part) = (i as f32 / RATE as f32, i as f32 / count as f32);
            turned += (tone.from + (tone.to - tone.from) * part) / RATE as f32;
            let sway = tone.sways * (TAU * SWAY * t).sin() / TAU;
            let turned = turned + sway;
            let mut wave = (TAU * turned).sin();
            for (times, loud) in tone.overtones {
                wave += loud * (TAU * turned * times).sin();
            }
            let fades = if tone.rings { (-5. * part).exp() } else { 1. };
            // Ends at nothing, and starts there: no click.
            let edges = (t / tone.swells).min((tone.lasts - t) / 0.02).clamp(0., 1.);
            *sample += tone.loud * wave * fades * edges;
        }
    }
    let dry = out.clone();
    for (after, loud) in echoes(sound) {
        let after = (after * RATE as f32) as usize;
        out.resize(out.len().max(dry.len() + after), 0.);
        for (sample, first) in out[after..].iter_mut().zip(&dry) {
            *sample += loud * first;
        }
    }
    if let Some(hz) = muffled(sound) {
        let part = 1. - (-TAU * hz / RATE as f32).exp();
        // Twice, to be steeper.
        for _ in 0..2 {
            let mut last = 0.;
            for sample in &mut out {
                last += part * (*sample - last);
                *sample = last;
            }
        }
    }
    let loudest = out.iter().fold(0f32, |peak, s| peak.max(s.abs()));
    let scale = if loudest > 0. {
        peak(sound) / loudest
    } else {
        0.
    };
    out.iter_mut().for_each(|s| *s *= scale);
    out
}

/// A WAV file of one channel in 16 bits.
fn wav(samples: &[f32]) -> Vec<u8> {
    let data = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend(b"RIFF");
    out.extend((36 + data).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(data.to_le_bytes());
    for sample in samples {
        let sample = (sample.clamp(-1., 1.) * f32::from(i16::MAX)) as i16;
        out.extend(sample.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_at_volume_0_leaves_it_to_the_next() {
        let (bell, alarm) = (
            Sound::BuiltIn(BuiltIn::Bell),
            Sound::BuiltIn(BuiltIn::Alarm),
        );
        let both = vec![(bell.clone(), 0), (alarm.clone(), 80)];
        assert_eq!(heard(both), [(alarm, 80)]);
        assert!(heard(vec![(bell, 0)]).is_empty());
    }

    #[test]
    fn one_that_can_not_be_played_leaves_it_to_the_next() {
        let gone = Sound::File("/nowhere/at-all.wav".into());
        let alarm = Sound::BuiltIn(BuiltIn::Alarm);
        let mut played = Vec::new();
        let failed = first_of(vec![gone.clone(), alarm.clone()], |sound| {
            let done = match sound {
                Sound::File(path) => play_file(path, 50, None),
                Sound::BuiltIn(_) => Ok(()),
            };
            done.inspect(|_| played.push(sound.clone()))
        });
        assert_eq!(played, std::slice::from_ref(&alarm));
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].0, gone);
        // Never both.
        let bell = Sound::BuiltIn(BuiltIn::Bell);
        let mut played = 0;
        first_of(vec![bell, alarm], |_| {
            played += 1;
            Ok(())
        });
        assert_eq!(played, 1);
    }

    #[test]
    fn sounds_are_short_loud_and_end_in_silence() {
        for sound in BuiltIn::ALL {
            let all = samples(sound);
            let secs = all.len() as f32 / RATE as f32;
            assert!((0.2..2.).contains(&secs), "{sound:?}: {secs}");
            let loudest = all.iter().fold(0f32, |p, s| p.max(s.abs()));
            let off = (loudest - peak(sound)).abs();
            assert!(off < 0.01, "{sound:?}: {loudest}");
            assert!(all[0].abs() < 0.01 && all.last().unwrap().abs() < 0.01);
            let wav = wav(&all);
            assert_eq!(wav.len(), 44 + all.len() * 2);
            assert_eq!(&wav[..4], b"RIFF");
        }
    }

    #[test]
    fn good_news_never_covers_an_alert() {
        let now = Instant::now();
        assert!(!is_silent(None, now));
        assert!(is_silent(Some(now), now));
        assert!(is_silent(Some(now), now + Duration::from_secs(4)));
        assert!(!is_silent(Some(now), now + Duration::from_secs(6)));
        // One that plays stops for it.
        let good = Turn::next(&GOOD);
        sounds();
        assert!(good.is_over());
    }

    #[test]
    fn one_that_is_gone_says_so() {
        let gone = play_file(Path::new("/nowhere/horn.ogg"), 50, None).unwrap_err();
        assert_eq!(gone.to_string(), "there's no file at /nowhere/horn.ogg");
    }

    #[test]
    fn one_tried_stops_for_the_next() {
        let sleep = || Command::new("sleep").arg("10").spawn().unwrap();
        let before = Instant::now();
        let turn = Turn::next(&WARNED);
        assert!(!turn.is_over());
        hush_warning();
        assert!(wait(sleep(), Some(turn)).unwrap());
        assert!(before.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_path_is_never_an_option() {
        for player in players(Path::new("/home/ana/--help.ogg"), 50) {
            let args: Vec<_> = player.get_args().map(|a| a.to_str().unwrap()).collect();
            assert_eq!(args[args.len() - 2..], ["--", "/home/ana/--help.ogg"]);
        }
        assert!(play_file(Path::new("-v"), 50, None).is_err());
        let [pipewire, pulse] = players(Path::new("/a"), 50);
        let has = |c: &Command, arg: &str| c.get_args().any(|a| a == arg);
        assert!(has(&pipewire, "--volume=0.1250"));
        assert!(has(&pulse, "--volume=32768"));
    }
}
