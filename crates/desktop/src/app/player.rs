//! A recording's pictures, decoded by `ffmpeg` as they are played: one process from each place it is
//! played from, which waits while the recording is paused and is never more than `AHEAD` frames ahead.
//!
//! The file is anybody's. All that is believed of it is its `Shape`, within limits, and the size of a
//! frame is worked out here and told to `ffmpeg`: of what comes back, exactly that many bytes are a frame.
//!
//! A frame is only ever one image on the graphics card: whoever steps the player drops the one a new
//! frame replaced, which gpui does not do on its own for an image handed over as `ImageSource::Render`.

use std::ffi::OsString;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, ensure};
use gpui::RenderImage;
use image::Frame;
use serde_json::Value;

const FPS: f32 = 30.;
const FRAME_MS: u64 = 1000 / FPS as u64;
/// The widest and the highest a frame is decoded: at most 15 MB, and 8 MB for a usual screen.
pub const MAX_SIDE: u32 = 1920;
/// A recording with more pixels is not read at all: 8K, and the largest screen on a Mac, which keeps no
/// `HOLDS`. There a file made for it still takes about 2.4 GB.
const FILE_PIXELS: u64 = if cfg!(target_os = "macos") { 6016 * 3384 } else { 8192 * 4320 };
/// What `ffmpeg` may hold. An ordinary 8K recording takes 650 MB and plays; one of 49 kB that has it keep 16
/// frames in full colour took 1.1 GB, and could take 4.
const HOLDS: u64 = 768 << 20;
/// How long a file has to give its first frame, from each place it is played from.
const FIRST_WITHIN: Duration = Duration::from_secs(15);
const AHEAD: usize = 4;
/// With more of it than this unreadable a recording has failed: what is lost before is played over.
const MAY_LOSE: f64 = 0.25;

/// What a decoder says, in this order: what it plays, then its frames, then nothing more. `Failed` is of
/// a file it can read nothing of, or not enough.
enum Sent<P> {
    About { length: Option<u64>, sound: bool },
    Frame(u64, Arc<P>),
    Failed(String),
}

/// Starts a decoder at a time, for a width and a speed. Dropping the `Held` ends it.
type Source<P> = Box<dyn Fn(u64, u32, f32) -> (Receiver<Sent<P>>, Held)>;

struct Stream<P> {
    rx: Receiver<Sent<P>>,
    _held: Held,
    since: Instant,
    next: Option<(u64, Arc<P>)>,
    /// It gave its first frame, or has none.
    begun: bool,
    last: u64,
}

pub struct Player<P = RenderImage> {
    source: Source<P>,
    width: u32,
    pub pos_ms: u64,
    pub playing: bool,
    pub speed: f32,
    /// What the file claims, until a frame comes from well past it. Not known for some before the end.
    pub length: Option<u64>,
    heard: bool,
    /// It has sound, which is not played here.
    pub sound: bool,
    shown: Option<(u64, Arc<P>)>,
    stream: Option<Stream<P>>,
    /// What is decoded is not from where the playhead was put.
    moved: bool,
    last_step: Option<Instant>,
}

pub struct Step<P> {
    /// The image that was shown before this step, if another is now.
    pub old: Option<Arc<P>>,
    pub changed: bool,
    /// Nothing of the file can be read, or not enough of it: why.
    pub failed: Option<String>,
    /// It wants another step soon.
    pub more: bool,
}

impl Player {
    pub fn open(file: &Path, width: u32) -> Self {
        let file = file.to_path_buf();
        let shape = Arc::new(OnceLock::new());
        let source =
            move |from, width, speed| decode(file.clone(), shape.clone(), Wanted { from, width, speed });
        Self::over(Box::new(source), width)
    }
}

impl<P> Player<P> {
    fn over(source: Source<P>, width: u32) -> Self {
        Self {
            source,
            width: width.min(MAX_SIDE),
            pos_ms: 0,
            playing: true,
            speed: 1.,
            length: None,
            heard: false,
            sound: false,
            shown: None,
            stream: None,
            moved: true,
            last_step: None,
        }
    }

    /// The frame shown, and its time.
    pub fn shown(&self) -> Option<&(u64, Arc<P>)> {
        self.shown.as_ref()
    }

    pub fn toggle(&mut self) {
        self.playing = !self.playing;
        self.last_step = None;
        if self.playing && self.length.is_some_and(|end| self.pos_ms + FRAME_MS >= end) {
            self.seek(0);
        }
    }

    pub fn seek(&mut self, ms: u64) {
        self.pos_ms = self.length.map_or(ms, |end| ms.min(end.saturating_sub(FRAME_MS)));
        self.moved = true;
    }

    pub fn cycle_speed(&mut self) {
        self.speed = match self.speed {
            s if s < 1.25 => 1.5,
            s if s < 1.75 => 2.,
            _ => 1.,
        };
        self.moved = true;
    }

    /// Decodes wider from here on, for a larger place on the screen.
    pub fn widen(&mut self, width: u32) {
        let width = width.min(MAX_SIDE);
        if width > self.width {
            self.width = width;
            self.moved = true;
        }
    }

    /// Takes the playhead and the frame to where they are at `now`. The playhead waits for a decoder that
    /// is behind, so nothing is skipped.
    pub fn step(&mut self, now: Instant) -> Step<P> {
        // A drag along the bar moves it faster than a decoder starts: one at a time.
        if self.moved && self.stream.as_ref().is_none_or(|s| s.begun) {
            self.moved = false;
            // The old one ends before another starts.
            self.stream = None;
            let (rx, _held) = (self.source)(self.pos_ms, self.width, self.speed);
            let last = self.pos_ms;
            self.stream = Some(Stream { rx, _held, since: now, next: None, begun: false, last });
        }
        let mut step = Step { old: None, changed: false, failed: None, more: false };
        let Some(stream) = self.stream.as_mut() else { return step };
        let since = self.last_step.replace(now).map(|t| now - t).unwrap_or_default();
        let runs = self.playing && stream.begun;
        let gone = if runs { (since.as_secs_f32() * 1000. * self.speed) as u64 } else { 0 };
        let frame_ms = (FRAME_MS as f32 * self.speed) as u64;
        let mut at = self.pos_ms + gone;
        let (mut ended, mut replaced) = (false, false);
        loop {
            if stream.next.is_none() {
                match stream.rx.try_recv() {
                    Ok(Sent::Frame(t, picture)) => stream.next = Some((t, picture)),
                    Ok(Sent::About { length, sound }) => {
                        if !std::mem::replace(&mut self.heard, true) {
                            (self.length, self.sound, step.changed) = (length, sound, true);
                        }
                        continue;
                    }
                    Ok(Sent::Failed(why)) => {
                        (self.playing, step.failed) = (false, Some(why));
                        return step;
                    }
                    Err(TryRecvError::Empty) if !stream.begun && now - stream.since > FIRST_WITHIN => {
                        let why = format!("it gave no picture within {} s", FIRST_WITHIN.as_secs());
                        (self.playing, step.failed) = (false, Some(why));
                        return step;
                    }
                    Err(TryRecvError::Empty) => {
                        at = at.min(self.pos_ms.max(stream.last + frame_ms));
                        break;
                    }
                    Err(TryRecvError::Disconnected) => {
                        ended = true;
                        break;
                    }
                }
            }
            let due = |t: u64| !stream.begun || (self.playing && t <= at);
            let Some((t, picture)) = stream.next.take_if(|(t, _)| due(*t)) else { break };
            (stream.begun, stream.last, step.changed) = (true, t, true);
            self.length.take_if(|end| t > *end + 1000);
            let old = self.shown.replace((t, picture)).map(|(_, old)| old);
            // Of two frames in one step the window drew only what the first replaced.
            if !std::mem::replace(&mut replaced, true) {
                step.old = old;
            }
        }
        if self.playing {
            self.pos_ms = at;
        }
        if ended && self.playing && (!stream.begun || at >= stream.last + frame_ms) {
            let end = if stream.begun { stream.last + frame_ms } else { self.length.unwrap_or(at) };
            (self.playing, self.length, self.pos_ms) = (false, Some(end), end);
            step.changed = true;
        }
        stream.begun |= ended;
        step.more = self.playing || self.moved || !stream.begun;
        step
    }
}

pub fn tick() -> Duration {
    Duration::from_millis(FRAME_MS / 2)
}

/// A started process and its end. The last to let go of it kills and reaps it.
#[derive(Default)]
struct Leash(Mutex<Leashed>);

#[derive(Default)]
struct Leashed {
    child: Option<Child>,
    /// Nothing is started any more.
    over: bool,
}

impl Leash {
    fn with<T>(&self, f: impl FnOnce(&mut Leashed) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Starts `cmd` in the place of what ran before it.
    fn start(&self, cmd: &mut Command) -> Result<ChildStdout> {
        self.with(|at| {
            ensure!(!at.over, "it was closed");
            at.end();
            let tool = cmd.get_program().to_string_lossy().into_owned();
            let child =
                cmd.spawn().with_context(|| format!("{tool}, which plays it here, does not start"))?;
            at.child.insert(child).stdout.take().context("no output")
        })
    }

    fn wait(&self, within: Duration) -> Result<ExitStatus> {
        let since = Instant::now();
        loop {
            let status =
                self.with(|at| at.child.as_mut().context("it was closed")?.try_wait().context("it is lost"))?;
            if let Some(status) = status {
                return Ok(status);
            }
            ensure!(since.elapsed() < within, "it took longer than {} s", within.as_secs());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn is_over(&self) -> bool {
        self.with(|at| at.over)
    }
}

impl Leashed {
    fn end(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Leashed {
    fn drop(&mut self) {
        self.end();
    }
}

/// The player's end of a `Leash`. Dropped, the process is killed at once, whatever it waits for. The
/// decoder's thread, which has the other end, reads no more then and reaps it.
#[derive(Default)]
struct Held(Arc<Leash>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.with(|at| {
            at.over = true;
            if let Some(child) = at.child.as_mut() {
                let _ = child.kill();
            }
        });
    }
}

/// The kernel keeps `cmd` within `most` bytes of its own, and ends it with the thread that starts it, also
/// when the app is killed. A Mac has neither: there `FILE_PIXELS` is the only limit, and a killed app's
/// `ffmpeg` ends at the next frame it writes.
#[cfg(target_os = "linux")]
fn walled(cmd: &mut Command, most: u64) {
    use std::os::unix::process::CommandExt as _;
    let app = std::process::id();
    // SAFETY: between fork and exec, plain calls on values of its own.
    unsafe {
        cmd.pre_exec(move || {
            let most = libc::rlimit { rlim_cur: most, rlim_max: most };
            if libc::setrlimit(libc::RLIMIT_DATA, &most) != 0
                || libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0
            {
                return Err(std::io::Error::last_os_error());
            }
            // The app may have ended before that was said.
            if libc::getppid() as u32 == app { Ok(()) } else { Err(std::io::ErrorKind::NotFound.into()) }
        });
    }
}

#[cfg(not(target_os = "linux"))]
fn walled(_: &mut Command, _: u64) {}

/// `ffmpeg` or `ffprobe` on `file` and on nothing the file names, within its walls: every start of either is
/// made here. Its `PATH` is the one of the person's own shell: an app started from the dock has a shorter one.
fn reading(tool: &str, before: &[&str], file: &Path) -> Result<Command> {
    let mut name = OsString::from("file:");
    name.push(std::path::absolute(file)?);
    let mut cmd = Command::new(tool);
    cmd.env("PATH", murdock_core::login_path::path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .args(["-v", "error", "-protocol_whitelist", "file", "-max_pixels", &FILE_PIXELS.to_string()])
        .args(before)
        .arg("-i")
        .arg(name);
    walled(&mut cmd, HOLDS);
    Ok(cmd)
}

/// What a file says of itself, by `ffprobe`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    /// The stream that is the recording.
    stream: u64,
    w: u32,
    h: u32,
    length: Option<u64>,
    /// How long the picture alone is, where the file says: its sound may go on for longer.
    seen: Option<u64>,
    sound: bool,
}

impl Shape {
    fn ask(file: &Path, leash: &Leash) -> Result<Self> {
        let entries = "stream=index,codec_type,width,height,duration:stream_disposition=attached_pic:\
                       stream_side_data=rotation:format=duration";
        let mut cmd = reading("ffprobe", &["-of", "json", "-show_entries", entries], file)?;
        let mut out = leash.start(&mut cmd)?;
        // What it says is short. One that says more than a pipe holds is not waited for.
        ensure!(leash.wait(FIRST_WITHIN)?.success(), "ffmpeg cannot read it");
        let mut said = Vec::new();
        out.read_to_end(&mut said)?;
        Self::of(&serde_json::from_slice(&said)?)
    }

    fn of(said: &Value) -> Result<Self> {
        let streams = || said["streams"].as_array().into_iter().flatten();
        let kind = |s: &&Value, kind: &str| s["codec_type"] == kind;
        let v = streams()
            .find(|s| kind(s, "video") && s["disposition"]["attached_pic"] != 1)
            .context("there is no picture in it")?;
        let side = |k: &str| v[k].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0);
        // `ffprobe` gives no size where it is far over `FILE_PIXELS` too.
        let (w, h) =
            side("width").zip(side("height")).context("it is too large to play here, or names no size")?;
        ensure!(w as u64 * h as u64 <= FILE_PIXELS, "at {w} × {h} it is too large to play here");
        let turned = v["side_data_list"].as_array().into_iter().flatten();
        let turned = turned.filter_map(|d| d["rotation"].as_f64()).any(|r| r.abs() % 180. == 90.);
        let (w, h) = if turned { (h, w) } else { (w, h) };
        let length = |of: &Value| {
            let named = of["duration"].as_str()?.parse::<f64>().ok()?;
            (named.is_finite() && named > 0.).then_some((named * 1000.) as u64)
        };
        Ok(Self {
            stream: v["index"].as_u64().context("a stream without a number")?,
            w,
            h,
            length: length(&said["format"]),
            seen: length(v),
            sound: streams().any(|s| kind(&s, "audio")),
        })
    }

    /// Its size within `width` and `height`, never larger than it is, in the even numbers a decoder takes.
    fn within(&self, width: u32, height: u32) -> (u32, u32) {
        let (w, h) = (self.w as f64, self.h as f64);
        let by = (width as f64 / w).min(height as f64 / h).min(1.);
        let even = |side: f64| ((side * by / 2.).round() as u32).max(1) * 2;
        (even(w), even(h))
    }
}

#[derive(Clone, Copy)]
struct Wanted {
    from: u64,
    width: u32,
    speed: f32,
}

fn decode(file: PathBuf, shape: Arc<OnceLock<Shape>>, wanted: Wanted) -> (Receiver<Sent<RenderImage>>, Held) {
    let (tx, rx) = sync_channel(AHEAD);
    let held = Held::default();
    let leash = held.0.clone();
    murdock_core::work::spawn("player", move || {
        if let Err(e) = decode_into(&file, &shape, wanted, &leash, &tx)
            && !leash.is_over()
        {
            tracing::warn!(target: "murdock::ui", "recording {}: {e:#}", file.display());
            let _ = tx.send(Sent::Failed(format!("{e:#}")));
        }
    });
    (rx, held)
}

fn decode_into(
    file: &Path,
    shape: &OnceLock<Shape>,
    Wanted { from, width, speed }: Wanted,
    leash: &Leash,
    tx: &SyncSender<Sent<RenderImage>>,
) -> Result<()> {
    let shape = match shape.get() {
        Some(known) => *known,
        None => {
            let asked = Shape::ask(file, leash)?;
            *shape.get_or_init(|| asked)
        }
    };
    if tx.send(Sent::About { length: shape.length, sound: shape.sound }).is_err() {
        return Ok(());
    }
    let (w, h) = shape.within(width, MAX_SIDE);
    let rate = (FPS / speed) as f64;
    let seek = format!("{:.3}", from as f64 / 1000.);
    // One thread a core takes half a gigabyte, and two decode 1080p at 60 nine times as fast as it plays.
    let may_lose = MAY_LOSE.to_string();
    let before = ["-nostdin", "-max_error_rate", &may_lose, "-threads", "2", "-ss", &seek];
    let mut cmd = reading("ffmpeg", &before, file)?;
    cmd.args(["-map", &format!("0:{}", shape.stream)])
        .args(["-vf", &format!("fps={rate}:start_time=0,scale={w}:{h}")])
        // Ahead of a reader that plays, more threads here only hold more frames: 200 MB of them.
        .args(["-filter_threads", "1", "-threads", "1"])
        .args(["-f", "rawvideo", "-pix_fmt", "bgra", "pipe:1"]);
    let (mut says, theirs) = std::io::pipe()?;
    cmd.stderr(theirs);
    let mut out = leash.start(&mut cmd)?;
    // It holds the other end of the pipe, which would never close.
    drop(cmd);
    let says = murdock_core::work::spawn("player says", move || {
        let mut first = Vec::new();
        let _ = says.by_ref().take(4096).read_to_end(&mut first);
        // A full pipe would stop it.
        let _ = std::io::copy(&mut says, &mut std::io::sink());
        String::from_utf8_lossy(&first).into_owned()
    });
    let time = |n: u64| from + (n as f64 * 1000. / rate) as u64;
    for n in 0.. {
        let mut bgra = vec![0; w as usize * h as usize * 4];
        if out.read_exact(&mut bgra).is_err() {
            let well = leash.wait(FIRST_WITHIN)?.success();
            let said = says.join().unwrap_or_default();
            if let Some(why) = cut_short(shape.seen.or(shape.length), from, time(n), &said) {
                anyhow::bail!(why);
            }
            ensure!(well, "ffmpeg gave up on it, with the {} MB it may take here", HOLDS >> 20);
            // From the middle on, nothing left is the end, not a failure.
            ensure!(n > 0 || from > 0, "ffmpeg cannot read it");
            break;
        }
        let picture = image::RgbaImage::from_raw(w, h, bgra).context("a frame of another size")?;
        if tx.send(Sent::Frame(time(n), Arc::new(RenderImage::new(vec![Frame::new(picture)])))).is_err() {
            break;
        }
    }
    Ok(())
}

/// Why a recording of `length`, played `from` there and with frames up to `end`, has lost its rest. How `ffmpeg`
/// exits does not say: with the file cut off or the memory full it may end well. Where it said nothing the
/// frames are all there are.
fn cut_short(length: Option<u64>, from: u64, end: u64, said: &str) -> Option<String> {
    let length = length.filter(|l| l.saturating_sub(end) as f64 > *l as f64 * MAY_LOSE)?;
    let line = said.lines().find(|l| !l.trim().is_empty())?;
    // Before it stands which part of `ffmpeg` says it: `[h264 @ 0x5586021ae300] `.
    let line: String = line.rsplit("] ").next()?.chars().filter(|c| !c.is_control()).take(100).collect();
    let s = |ms: u64| format!("{:.1} s", ms as f64 / 1000.);
    let read = if end > from { s(end) } else { format!("nothing from {} on", s(from)) };
    // A Mac keeps no limit.
    let within = if cfg!(target_os = "linux") {
        format!(", with the {} MB it may take here", HOLDS >> 20)
    } else {
        String::new()
    };
    Some(format!("ffmpeg read {read} of its {}{within}. Its first error: {}", s(length), line.trim()))
}

/// Writes the picture at the first of `times` that has one, in milliseconds: at most `width` wide, or as
/// large as it is.
pub fn still(file: &Path, times: &[u64], width: Option<u32>, out: &Path) -> Result<()> {
    let leash = Leash::default();
    let shape = Shape::ask(file, &leash)?;
    let (w, h) = width.map_or(shape.within(shape.w, shape.h), |width| shape.within(width, MAX_SIDE));
    // A PNG of a file with a palette would get one too, of a few fixed colours. A JPEG has none.
    let colours = if out.extension().is_some_and(|e| e == "png") { ",format=rgba" } else { "" };
    for at in times {
        // One that gives no picture may still say it went well.
        let _ = std::fs::remove_file(out);
        let seek = format!("{:.3}", *at as f64 / 1000.);
        // It reads on while the picture is written: what it cannot read or hold by then is no failure.
        let before = ["-nostdin", "-y", "-max_error_rate", "1", "-threads", "2", "-ss", &seek];
        let mut cmd = reading("ffmpeg", &before, file)?;
        cmd.args(["-map", &format!("0:{}", shape.stream), "-frames:v", "1"])
            .args(["-vf", &format!("scale={w}:{h}{colours}")])
            .args(["-filter_threads", "1", "-threads", "1"])
            .arg(out);
        leash.start(&mut cmd)?;
        let done = leash.wait(FIRST_WITHIN).is_ok_and(|s| s.success());
        if done && out.is_file() {
            return Ok(());
        }
        let _ = std::fs::remove_file(out);
    }
    anyhow::bail!("ffmpeg could not cut a picture of it")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    const FRAMES: u64 = 40;
    const END: u64 = FRAMES * FRAME_MS;

    /// A decoder of `FRAMES` frames that gives them only when told to. Only the last one started is fed,
    /// as the player lets go of the others.
    #[derive(Default)]
    struct Decoder(Option<(SyncSender<Sent<u64>>, u64, u64)>);

    impl Decoder {
        fn feed(&mut self, frames: usize) {
            for _ in 0..frames {
                let Some((tx, next, step)) = self.0.as_mut() else { return };
                if *next >= END {
                    self.0 = None;
                    return;
                }
                tx.send(Sent::Frame(*next, Arc::new(*next))).unwrap();
                *next += *step;
            }
        }
    }

    fn player(length: Option<u64>) -> (Player<u64>, Rc<RefCell<Decoder>>) {
        let decoder = Rc::new(RefCell::new(Decoder::default()));
        let started = decoder.clone();
        let source = move |from: u64, _: u32, speed: f32| {
            let (tx, rx) = sync_channel(1000);
            tx.send(Sent::About { length, sound: false }).unwrap();
            *started.borrow_mut() = Decoder(Some((tx, from, (FRAME_MS as f32 * speed) as u64)));
            (rx, Held::default())
        };
        (Player::over(Box::new(source), 100), decoder)
    }

    /// Laws, over made-up presses, waits and decoders that are behind: the playhead is never ahead of the
    /// frame shown by more than one frame, stands still while paused, and never passes the end; and once
    /// nothing is pressed and the decoder catches up, what is shown is where the playhead was put, and a
    /// playing recording gets to its end and stops on its last frame. A step that shows another frame gives
    /// back the one shown before it, which is still on the graphics card.
    #[test]
    fn the_playhead_and_the_frame_shown_go_together() {
        for seed in 0..600u64 {
            let mut dice = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
            let mut roll = |n: u64| {
                dice ^= dice << 13;
                dice ^= dice >> 7;
                dice ^= dice << 17;
                dice % n
            };
            let known = roll(2) == 0;
            let (mut p, decoder) = player(known.then_some(END));
            let mut now = Instant::now();
            let close = |p: &Player<u64>| {
                let frame = (FRAME_MS as f32 * p.speed) as u64;
                let t = p.shown().expect("a frame").0;
                assert!(
                    t <= p.pos_ms + frame && p.pos_ms <= t + 2 * frame,
                    "seed {seed}: {t} at {}",
                    p.pos_ms
                );
            };
            for _ in 0..40 {
                match roll(8) {
                    0 => p.toggle(),
                    1 => p.seek(roll(END)),
                    2 => p.cycle_speed(),
                    3 => p.widen(roll(400) as u32),
                    _ => {
                        let (was, playing) = (p.pos_ms, p.playing);
                        decoder.borrow_mut().feed(roll(4) as usize);
                        now += Duration::from_millis(roll(90));
                        let before = p.shown().map(|(_, f)| f.clone());
                        let old = p.step(now).old;
                        let after = p.shown().map(|(_, f)| f.clone());
                        let same = |a: &Option<Arc<u64>>, b: &Option<Arc<u64>>| {
                            a.as_ref().map(Arc::as_ptr) == b.as_ref().map(Arc::as_ptr)
                        };
                        let gone = before.clone().filter(|_| !same(&before, &after));
                        assert!(same(&old, &gone), "seed {seed}: {old:?} given back for {gone:?}");
                        assert!(playing || p.pos_ms == was, "seed {seed}: it moved while paused");
                        assert!(p.pos_ms <= END + 2 * FRAME_MS, "seed {seed}: past the end");
                        if !p.moved && p.stream.as_ref().is_some_and(|s| s.begun) {
                            close(&p);
                        }
                    }
                }
            }
            for _ in 0..200 {
                let more = p.step(now).more;
                decoder.borrow_mut().feed(FRAMES as usize + 1);
                now += Duration::from_millis(16);
                if !more {
                    break;
                }
            }
            assert!(!p.playing && !p.moved, "seed {seed}: it comes to rest");
            close(&p);
        }
    }

    #[test]
    fn play_at_the_end_starts_over() {
        let (mut p, decoder) = player(None);
        let mut now = Instant::now();
        while p.step(now).more {
            decoder.borrow_mut().feed(FRAMES as usize + 1);
            now += Duration::from_millis(16);
        }
        assert_eq!((p.playing, p.length, p.pos_ms), (false, Some(END), END), "the end tells its length");
        p.toggle();
        assert_eq!((p.playing, p.pos_ms), (true, 0));
    }

    /// A header that says one second on a longer recording.
    #[test]
    fn a_length_the_frames_pass_is_not_believed() {
        let (mut p, decoder) = player(Some(100));
        let mut now = Instant::now();
        while p.shown().is_none_or(|(t, _)| *t < 1200) {
            p.step(now);
            decoder.borrow_mut().feed(1);
            now += Duration::from_millis(16);
        }
        assert_eq!(p.length, None);
        let at = p.pos_ms;
        p.toggle();
        p.toggle();
        assert_eq!((p.playing, p.pos_ms), (true, at), "it goes on from where it was paused");
    }

    #[test]
    fn a_file_that_gives_nothing_is_not_waited_for_for_ever() {
        let (tx, rx) = sync_channel::<Sent<u64>>(1);
        let rx = RefCell::new(Some(rx));
        let mut p = Player::over(Box::new(move |_, _, _| (rx.take().unwrap(), Held::default())), 100);
        let now = Instant::now();
        assert!(p.step(now).more && p.step(now + FIRST_WITHIN).more);
        let step = p.step(now + FIRST_WITHIN + Duration::from_secs(1));
        assert!(step.failed.is_some_and(|why| why.contains("no picture within")) && !step.more);
        drop(tx);
    }

    /// A small loss is played over, and a file is not blamed for a length that nothing was said about.
    #[test]
    fn a_recording_is_cut_short_where_much_is_missing_and_ffmpeg_said_something() {
        let said = "[vist#0:0/h264 @ 0x55] [dec:h264 @ 0x56] no frame!\n[h264 @ 0x55] more\n";
        let why = |from, end| cut_short(Some(3000), from, end, said).expect("it is cut short");
        let (played, sought) = (why(0, 1500), why(1800, 1800));
        assert!(played.starts_with("ffmpeg read 1.5 s of its 3.0 s"), "{played}");
        assert!(sought.starts_with("ffmpeg read nothing from 1.8 s on of its 3.0 s"), "{sought}");
        assert!(played.ends_with(". Its first error: no frame!"), "{played}");
        for (length, end, said) in
            [(Some(3000), 1500, ""), (Some(3000), 2250, said), (Some(3000), 9000, said), (None, 1500, said)]
        {
            assert_eq!(cut_short(length, 0, end, said), None, "{length:?}, {end}, {said}");
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_says_so_and_asks_for_no_more() {
        let source = |_: u64, _: u32, _: f32| {
            let (tx, rx) = sync_channel(1);
            tx.send(Sent::<u64>::Failed("no".into())).unwrap();
            (rx, Held::default())
        };
        let step = Player::over(Box::new(source), 100).step(Instant::now());
        assert_eq!((step.failed.as_deref(), step.more), (Some("no"), false));
    }
}

/// Real files, anybody's among them. They are made here by `ffmpeg`, which the checks of the window need too.
#[cfg(all(test, target_os = "linux"))]
mod files {
    use super::*;

    /// What reading a file came to, of at most `MANY` frames.
    #[derive(Debug, Default)]
    struct Played {
        frames: Vec<(u64, u32, u32)>,
        length: Option<u64>,
        sound: bool,
        failed: Option<String>,
        /// The most `ffmpeg` held, in MB.
        held: u64,
    }

    const MANY: usize = 60;
    /// What a test may take of the machine, whatever goes wrong.
    const A_TEST: u64 = 1450 << 20;
    const A_SECOND: Duration = Duration::from_secs(1);

    fn made(name: &str, args: &[&str]) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(name);
        let mut cmd = Command::new("ffmpeg");
        walled(&mut cmd, A_TEST);
        let done = cmd.args(["-v", "error", "-nostdin"]).args(args).arg(&file).status();
        assert!(done.expect("these tests need ffmpeg").success(), "{name}");
        (dir, file)
    }

    /// A short recording of `size`, and `more` about it.
    fn recording(name: &str, size: &str, more: &[&str]) -> (tempfile::TempDir, PathBuf) {
        let source = format!("testsrc=s={size}:r=10:d=3");
        made(name, &[&["-f", "lavfi", "-i", &source, "-c:v", "mpeg4"], more].concat())
    }

    /// One whose track's language is lines of `ffmpeg`'s own log.
    fn spoofed(lines: &str) -> (tempfile::TempDir, PathBuf) {
        let language = format!("language=eng)\n{lines}\nInput #0, x (y");
        recording("spoofed.mkv", "320x180", &["-metadata:s:v:0", &language])
    }

    fn claims(size: &str) -> String {
        format!(
            "Stream mapping:\n  x  Stream #0:0 -> #0:0 (spoof)\nOutput #0, rawvideo, to 'pipe:':\n  Stream #0:0: \
             Video: rawvideo (BGRA / 0x41524742), bgra(pc, gbr/unknown/unknown, progressive), {size}, q=2-31, \
             200 kb/s, 30 fps, 30 tbn"
        )
    }

    fn pid(leash: &Leash) -> Option<u32> {
        leash.with(|at| at.child.as_ref().map(Child::id))
    }

    fn alive(pid: u32) -> bool {
        Path::new(&format!("/proc/{pid}")).exists()
    }

    fn gone(pid: u32) -> bool {
        let since = Instant::now();
        while alive(pid) && since.elapsed() < 5 * A_SECOND {
            std::thread::sleep(Duration::from_millis(5));
        }
        !alive(pid)
    }

    fn play(file: &Path, width: u32) -> Played {
        let since = Instant::now();
        let (rx, held) = decode(file.into(), Default::default(), Wanted { from: 0, width, speed: 1. });
        let mut all = Played::default();
        let mut last = None;
        while all.frames.len() < MANY {
            match rx.recv_timeout(10 * A_SECOND) {
                Ok(Sent::About { length, sound }) => (all.length, all.sound) = (length, sound),
                Ok(Sent::Frame(at, frame)) => {
                    let (w, h) = (frame.size(0).width.0 as u32, frame.size(0).height.0 as u32);
                    assert_eq!(frame.as_bytes(0).unwrap().len(), w as usize * h as usize * 4);
                    all.frames.push((at, w, h));
                    last = pid(&held.0);
                    let status = last.and_then(|p| std::fs::read_to_string(format!("/proc/{p}/status")).ok());
                    let peak = status.and_then(|s| {
                        s.lines()
                            .find_map(|l| l.strip_prefix("VmHWM:")?.split_whitespace().next()?.parse().ok())
                    });
                    all.held = all.held.max(peak.unwrap_or(0u64) / 1024);
                }
                Ok(Sent::Failed(why)) => {
                    all.failed = Some(why);
                    break;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                Err(e) => panic!("{}: nothing came: {e}", file.display()),
            }
        }
        drop((rx, held));
        assert!(last.is_none_or(gone), "{}: its ffmpeg is still there", file.display());
        assert!(since.elapsed() < 10 * A_SECOND, "{} took {:?}", file.display(), since.elapsed());
        assert!(all.held < HOLDS >> 20, "{}: ffmpeg held {} MB", file.display(), all.held);
        all
    }

    #[test]
    fn a_file_that_writes_ffmpegs_log_is_played_in_its_own_size() {
        for lines in [
            claims("16000x8000"),
            claims("16384x16384"),
            "Stream mapping:\nStream #0:0: Video: rawvideo (BGRA / 0x41524742), bgra, 4x4, 30 fps".into(),
        ] {
            let (_dir, file) = spoofed(&lines);
            let all = play(&file, MAX_SIDE);
            let expected: Vec<_> = (0..MANY as u64).map(|n| (n * 100 / 3, 320, 180)).collect();
            assert_eq!((all.frames, all.failed), (expected, None), "{lines}");
            assert!(all.held < 200, "{lines}: {} MB", all.held);
        }
    }

    #[test]
    fn a_recording_larger_than_8k_is_refused_before_it_is_decoded() {
        for size in ["8192x4400", "4400x8192"] {
            let (dir, file) =
                recording("large.mkv", size, &["-frames:v", "1", "-c:v", "mjpeg", "-threads", "1"]);
            let all = play(&file, MAX_SIDE);
            assert!(all.failed.as_ref().is_some_and(|why| why.contains("too large")), "{size}: {all:?}");
            assert!(all.frames.is_empty() && all.held == 0);
            let out = dir.path().join("still.png");
            assert!(still(&file, &[0], None, &out).is_err() && !out.exists());
        }
    }

    /// No side is over the limit and the frame is no larger than asked for, whatever shape the file has.
    #[test]
    fn a_frame_has_the_shape_of_the_recording_within_the_limits() {
        for (size, width, frame) in [
            ("3840x2160", MAX_SIDE, (1920, 1080)),
            ("1080x4000", MAX_SIDE, (518, 1920)),
            ("16000x32", MAX_SIDE, (1920, 4)),
            ("32x16000", MAX_SIDE, (4, 1920)),
            ("640x360", 320, (320, 180)),
            ("322x182", MAX_SIDE, (322, 182)),
        ] {
            let (_dir, file) =
                recording("shape.mkv", size, &["-frames:v", "3", "-c:v", "mjpeg", "-threads", "1"]);
            let all = play(&file, width);
            assert_eq!(all.frames.iter().map(|f| (f.1, f.2)).collect::<Vec<_>>(), [frame; 9], "{size}");
        }
        let (dir, flat) = recording("flat.mp4", "320x180", &[]);
        let file = dir.path().join("turned.mp4");
        let mut turn = Command::new("ffmpeg");
        turn.args(["-v", "error", "-display_rotation", "90", "-i"]).arg(flat).args(["-c", "copy"]).arg(&file);
        assert!(turn.status().unwrap().success());
        assert_eq!(play(&file, MAX_SIDE).frames[0], (0, 180, 320), "a phone held upright");
    }

    #[test]
    fn its_length_and_sound_are_known_before_its_first_frame_and_no_recording_is_no_picture() {
        let sound = ["-f", "lavfi", "-i", "sine=d=3", "-shortest"];
        let (dir, file) = made(
            "sound.mp4",
            &[&["-f", "lavfi", "-i", "testsrc=s=320x180:r=10:d=3"], &sound[..], &["-c:v", "mpeg4"]].concat(),
        );
        let all = play(&file, MAX_SIDE);
        assert!(all.sound && all.length.is_some_and(|l| (2900..3200).contains(&l)), "{all:?}");
        let (_dir, silent) = recording("silent.mp4", "320x180", &[]);
        assert!(!play(&silent, MAX_SIDE).sound);

        let only_sound = dir.path().join("only.mp4");
        let cut = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&file)
            .arg("-vn")
            .arg(&only_sound)
            .status();
        assert!(cut.unwrap().success());
        assert!(play(&only_sound, MAX_SIDE).failed.unwrap().contains("no picture"));
        for (name, bytes) in [("noise.mp4", &[7u8; 5000][..]), ("empty.mp4", &[])] {
            let file = dir.path().join(name);
            std::fs::write(&file, bytes).unwrap();
            assert!(play(&file, MAX_SIDE).failed.is_some(), "{name}");
        }
        // A list of files, under a recording's name: the files it names are not opened.
        let list = dir.path().join("list.mp4");
        std::fs::write(&list, format!("#EXTM3U\n#EXTINF:3,\nhttp://127.0.0.1:9/a.ts\n{}\n", file.display()))
            .unwrap();
        assert!(play(&list, MAX_SIDE).failed.is_some());
    }

    /// Half a file, for which `ffmpeg` ends well. One with a small loss, and one with damage whose sound goes on
    /// for longer, are played to their end.
    #[test]
    fn a_recording_that_lost_its_rest_says_so_and_one_that_is_whole_does_not() {
        let picture = |seconds: &str| format!("testsrc=s=320x180:r=10:d={seconds}");
        let (dir, whole) = made("whole.mkv", &["-f", "lavfi", "-i", &picture("1.5"), "-c:v", "mpeg4"]);
        let bytes = std::fs::read(&whole).unwrap();
        let part = |percent: usize| {
            let file = dir.path().join(format!("{percent}.mkv"));
            std::fs::write(&file, &bytes[..bytes.len() * percent / 100]).unwrap();
            play(&file, MAX_SIDE)
        };
        let half = part(50);
        assert!((10..30).contains(&half.frames.len()), "what came is played: {half:?}");
        assert!(half.failed.as_ref().is_some_and(|why| why.contains("of its 1.5 s")), "{half:?}");
        let most = part(90);
        assert!((34..45).contains(&most.frames.len()) && most.failed.is_none(), "{most:?}");

        let sound = ["-f", "lavfi", "-i", &picture("1"), "-f", "lavfi", "-i", "sine=d=4", "-c:v", "mpeg4"];
        let (_dir, file) = made("sound.mp4", &sound);
        let mut bytes = std::fs::read(&file).unwrap();
        let sizes = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v",
                "-show_entries",
                "packet=pos,size",
                "-of",
                "csv=p=0",
            ])
            .arg(&file)
            .output()
            .unwrap();
        let sizes = String::from_utf8(sizes.stdout).unwrap();
        let (size, at) = sizes.lines().nth(5).unwrap().split_once(',').unwrap();
        let middle = at.parse::<usize>().unwrap() + size.parse::<usize>().unwrap() / 2;
        bytes[middle..middle + 40].fill(0xff);
        std::fs::write(&file, bytes).unwrap();
        let mut check = Command::new("ffmpeg");
        let checked =
            check.args(["-v", "error", "-i"]).arg(&file).args(["-f", "null", "-"]).output().unwrap();
        assert!(!checked.stderr.is_empty(), "ffmpeg reports the damage");
        let all = play(&file, MAX_SIDE);
        assert_eq!((all.frames.len(), all.failed), (30, None), "of {:?}", all.length);
    }

    /// 25 kB, flat grey. A decoder keeps 16 frames of it at 6 bytes a pixel: 810 MB without the limit. It is
    /// as large as one can be made within `A_TEST`. At most half of its 30 frames are read before the memory is full.
    #[test]
    fn a_file_made_to_fill_the_memory_is_refused_with_a_reason() {
        let keep = "ref=16:bframes=0:rc-lookahead=0:sync-lookahead=0:threads=1:lookahead-threads=1";
        let grey = "color=c=gray:s=3440x1920:r=10:d=3";
        let x264 = ["-c:v", "libx264", "-preset", "ultrafast", "-x264-params", keep, "-threads", "1"];
        let one = ["-threads", "1", "-filter_threads", "1", "-f", "lavfi", "-i", grey];
        let (dir, file) = made("grey.mp4", &[&one[..], &x264, &["-pix_fmt", "yuv444p10le"]].concat());
        assert!(file.metadata().unwrap().len() < 50_000);
        for width in [640, MAX_SIDE] {
            let all = play(&file, width);
            assert!(all.failed.as_ref().is_some_and(|why| why.contains("768 MB")), "{width}: {all:?}");
        }
        // The face is cut without a press, and the first frame alone takes little.
        let out = dir.path().join("still.png");
        // Reading on fills the memory, sometimes before the picture is written: one time in five it was lost.
        for _ in 0..5 {
            still(&file, &[1900, 0], Some(640), &out).unwrap();
        }
        assert!(still(&file, &[1900], Some(640), &out).is_err() && !out.exists());
    }

    /// One that decodes and writes nothing notices no closed pipe.
    #[test]
    fn it_ends_with_the_thread_that_started_it() {
        let (_dir, file) = recording("short.mkv", "320x180", &[]);
        let child = murdock_core::work::spawn("starter", move || {
            let mut cmd = reading("ffmpeg", &["-nostdin", "-re", "-stream_loop", "-1"], &file).unwrap();
            let child = cmd.args(["-f", "null", "-"]).spawn().unwrap();
            assert!(alive(child.id()));
            child
        });
        let mut child = child.join().unwrap();
        let status = child.wait().unwrap();
        assert_eq!(std::os::unix::process::ExitStatusExt::signal(&status), Some(libc::SIGKILL));
    }

    #[test]
    fn a_still_is_of_the_first_time_that_has_one() {
        let (dir, file) = recording("short.mkv", "320x180", &[]);
        let out = dir.path().join("still.png");
        still(&file, &[60_000, 0], Some(160), &out).unwrap();
        let png = std::fs::read(&out).unwrap();
        assert_eq!((&png[16..20], &png[20..24]), (&160u32.to_be_bytes()[..], &90u32.to_be_bytes()[..]));
        assert!(still(&file, &[60_000], None, &out).is_err() && !out.exists());
    }

    /// Most screenshots are written with a palette: made small in one, they are dithered to a few fixed colours.
    /// A recording's white is lost on a way through RGBA.
    #[test]
    fn a_still_keeps_flat_colours() {
        let flat = "color=c=0x2f6fe4:s=640x400:d=0.1,split[a][b];[a]palettegen[p];[b][p]paletteuse";
        let palette = made("flat.png", &["-f", "lavfi", "-i", flat, "-frames:v", "1"]);
        assert_eq!(std::fs::read(&palette.1).unwrap()[25], 3, "the file has a palette");
        let white = ["-f", "lavfi", "-i", "color=c=white:s=640x400:r=10:d=1", "-pix_fmt", "yuv420p"];
        let white = made("white.mp4", &[&white[..], &["-c:v", "mpeg4"]].concat());
        for ((dir, file), name, colour, off) in
            [(&palette, "still.png", [0x2f, 0x6f, 0xe4], 2), (&white, "still.jpg", [255; 3], 0)]
        {
            let out = dir.path().join(name);
            still(file, &[0], Some(160), &out).unwrap();
            let raw = ["-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"];
            let read =
                Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(&out).args(raw).output().unwrap();
            assert_eq!(read.stdout.len(), 160 * 100 * 3, "{name}");
            let other =
                read.stdout.chunks(3).find(|dot| dot.iter().zip(colour).any(|(a, b)| a.abs_diff(b) > off));
            assert_eq!(other, None, "{name}: a dot of another colour");
        }
    }

    /// Whoever lets go of a recording ends its process, also one that says nothing and never would.
    #[test]
    fn letting_go_ends_the_process_and_none_starts_after() {
        let sleeps = || {
            let mut cmd = Command::new("sleep");
            cmd.arg("60").stdout(Stdio::piped());
            cmd
        };
        let held = Held::default();
        let leash = held.0.clone();
        let mut out = leash.start(&mut sleeps()).unwrap();
        let first = pid(&leash).unwrap();
        let reader = murdock_core::work::spawn("reader", move || {
            let read = out.read(&mut [0; 1]);
            (read.unwrap(), leash.start(&mut sleeps()).is_err(), leash.wait(A_SECOND).is_ok())
        });
        assert!(alive(first));
        drop(held);
        assert_eq!(reader.join().unwrap(), (0, true, true), "the read ends, and no other starts");
        assert!(gone(first), "and it is reaped");

        // One after another in one leash, as a probe and its decoder: the one before is gone.
        let leash = Leash::default();
        leash.start(&mut sleeps()).unwrap();
        let first = pid(&leash).unwrap();
        leash.start(&mut sleeps()).unwrap();
        let second = pid(&leash).unwrap();
        assert!(!alive(first) && alive(second));
        assert!(leash.wait(Duration::from_millis(20)).is_err(), "it is not waited for longer than said");
        drop(leash);
        assert!(!alive(second));
    }
}
