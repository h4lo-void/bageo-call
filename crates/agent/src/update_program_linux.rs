// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Updating the Linux archive (the folder with `agent` and `start.sh`) with
//! one press ([super]): the same checks and the same signed list as the
//! Windows setup and the Mac app, then the release's archive for this
//! processor (`bageo-call-<x.y.z>-linux-<x64|arm64>.tar.gz`, picked by
//! `std::env::consts::ARCH`, [tar_in_sums]). A release without one for this
//! processor offers no button ([crate::updates]): the how-to stays.
//!
//! - Not offered, nor started, when the program folder cannot be written
//!   ([Outcome::NotWritable]; the how-to says why), nor where a folder the
//!   new version writes into cannot.
//! - The archive is unpacked only once its checksum is the signed one, into
//!   [WORK_DIR]`/new` in the program folder (the same disk, so the swap is
//!   renames), entry by entry ([unpack]): only files and folders, each inside
//!   the archive's one folder (`bageo-call-<x.y.z>-linux-<arch>/`); a path
//!   that leads out of it (`..`, a whole path), a link of any kind, any other
//!   entry, a file or the whole larger than [LIMITS], or more entries: the
//!   update stops and what was unpacked goes. Then the new version is
//!   checked ([check_stage]): its `agent` is a program for this processor,
//!   `start.sh` and `assets` are there, and the system's loader finds what
//!   it needs to start here ([loads]; a library missing, a C library too
//!   old: nothing is replaced).
//! - [WORK_DIR] is Bageo's own before anything is put in it ([own_work_dir]):
//!   a folder of this user only it can enter (0700), never a link.
//! - `pending.json` as on the other systems, then Bageo closes as on a Mac,
//!   only after a last look for calls ([super::close_or_stay], [super::leave]).
//!   A call that keeps Bageo removes `pending.json` and the new version.
//! - Once Bageo has stopped listening, it checks the new version again
//!   ([verify_stage]: each file a plain one, with one name, as it was
//!   unpacked) and swaps the files itself
//!   ([swap_and_restart]): each file of the new version takes the place of
//!   the old one (a rename over it, so `agent` is never missing), the old one
//!   kept in [WORK_DIR]`/old` (one version kept); folders are gone through
//!   file by file, so what the owner added to them stays. [KEEP] (`.env`,
//!   `platform-tools`, the data folder) and anything the release does not
//!   have are never touched. Each step is noted first in [JOURNAL]: a step
//!   that fails puts back every step before it, and a swap stopped halfway
//!   (the computer went off) is put back at the next start ([clear_at_start]).
//! - Then the new Bageo starts in this same process (`exec`): the program's
//!   path as it was started, its arguments, its environment and its working
//!   folder, so `./start.sh` in a terminal and a service both run on. The
//!   path is read before the swap (afterwards `/proc/self/exe` names the old
//!   file). When it cannot start, the old files go back and the old Bageo
//!   starts again. The folder keeps its name, version and all. A new Bageo
//!   that starts and then ends on its own is not put back: the version from
//!   before stays in [WORK_DIR]`/old` until the next update.
//! - An update that ends without the new version says why in
//!   `{data}/updates/`[ENDED_FILE], for the page that waits ([super::program_ended]).
//! - Every path is a whole one; no shell is run.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{self, Read, Write as _};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::{
    check_sums, download, fetch_signed_with, fetch_sums, file_in_sums, mac::clear_path, pending_fresh, released_version, stop, writable, write_pending, Answer, Offer,
    Outcome, Pending, Place, Running, Stop, BAGEO_VERSION, DOWNLOAD_TIMEOUT, MAX_SETUP_BYTES, PENDING_FILE, SUMS_TIMEOUT, UPDATES_DIR,
};
use crate::calls_http::CallsState;
use crate::pack_update::{self, Source};

/// In the program folder: where an update unpacks, keeps the version from
/// before and notes its swap. Never part of a release.
pub(super) const WORK_DIR: &str = ".bageo-update";
const NEW_DIR: &str = "new";
const OLD_DIR: &str = "old";
const JOURNAL: &str = "swap.journal";
/// A larger [JOURNAL] is not read: a swap notes two lines a file.
const MAX_JOURNAL_BYTES: u64 = 4 * 1024 * 1024;
/// In `{data}/updates`: how the last update ended when the new version did
/// not take the place of this one ([note_ended]).
pub(super) const ENDED_FILE: &str = "ended.json";
const MAX_ENDED_BYTES: u64 = 4 * 1024;
/// How long the system's loader may take to look at the new Bageo ([loads]).
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
/// At the top of the program folder, never replaced, moved or removed: the
/// owner's settings, the adb download, the data folder (`data/calls` from
/// `start.sh`) and the update's own folder.
const KEEP: [&str; 4] = [".env", "platform-tools", "data", WORK_DIR];
/// What the new version must have besides Bageo itself.
const START_SH: &str = "start.sh";
const ASSETS: &str = "assets";

/// The most an archive may unpack to.
pub(super) struct Limits {
    /// One file.
    pub(super) file: u64,
    /// All files together.
    pub(super) total: u64,
    /// Entries (files, folders, names).
    pub(super) entries: usize,
}

/// An assumption: the 2.7 archive unpacks to well under 200 MB in about a
/// hundred files; this leaves room and still stops an endless one.
pub(super) const LIMITS: Limits = Limits { file: MAX_SETUP_BYTES, total: 1024 * 1024 * 1024, entries: 20_000 };
/// The deepest path taken, and the longest name.
const MAX_DEPTH: usize = 32;
const MAX_NAME: usize = 255;
/// A GNU long name or a pax header larger than this is refused.
const MAX_META: u64 = 64 * 1024;

/// The name a release gives the archive for this processor
/// (`std::env::consts::ARCH`); None for any other.
pub(super) fn tar_arch(arch: &str) -> Option<&'static str> {
    match arch {
        "x86_64" => Some("x64"),
        "aarch64" => Some("arm64"),
        _ => None,
    }
}

/// The archive's file name in Bageo's release `ver`.
#[cfg(test)]
fn tar_name(ver: &str, arch: &str) -> String {
    format!("bageo-call-{ver}-linux-{arch}.tar.gz")
}

/// The version of an archive's file name for `arch`, when it is one (`x.y.z`).
fn tar_version<'a>(name: &'a str, arch: &str) -> Option<&'a str> {
    released_version(name, &format!("-linux-{arch}.tar.gz"))
}

/// The one archive for `arch` a checksum list names: (version, file, sha256).
fn tar_in_sums(text: &str, arch: &str) -> Result<(String, String, String), String> {
    file_in_sums(text, &format!("archive for linux-{arch}"), |name| tar_version(name, arch))
}

/// The machine an ELF program is built for (`e_machine`), for `arch`.
fn elf_machine(arch: &str) -> Option<u16> {
    match arch {
        "x64" => Some(62),
        "arm64" => Some(183),
        _ => None,
    }
}

/// `path` is a 64-bit, little-endian Linux program for `arch`.
fn runs_here(path: &Path, arch: &str) -> bool {
    let mut head = [0u8; 20];
    let read = std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head));
    read.is_ok() && head[..4] == *b"\x7fELF" && head[4] == 2 && head[5] == 1 && elf_machine(arch) == Some(u16::from_le_bytes([head[18], head[19]]))
}

/// The loader (`PT_INTERP`) the 64-bit, little-endian program at `path`
/// names; None for one that needs none.
fn elf_interp(path: &Path) -> io::Result<Option<PathBuf>> {
    use std::io::{Seek, SeekFrom};
    const PT_INTERP: u32 = 3;
    let le16 = |b: &[u8], at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
    let le64 = |b: &[u8], at: usize| b[at..at + 8].iter().rev().fold(0u64, |n, x| (n << 8) | u64::from(*x));
    let mut f = std::fs::File::open(path)?;
    let mut h = [0u8; 64];
    f.read_exact(&mut h)?;
    let (phoff, phentsize, phnum) = (le64(&h, 32), u64::from(le16(&h, 54)), le16(&h, 56));
    if phnum == 0 {
        return Ok(None);
    }
    if phentsize < 56 || phnum > 256 {
        return Err(bad("program headers that do not read"));
    }
    for i in 0..u64::from(phnum) {
        let mut ph = [0u8; 56];
        f.seek(SeekFrom::Start(phoff.checked_add(i * phentsize).ok_or_else(|| bad("program headers that do not read"))?))?;
        f.read_exact(&mut ph)?;
        if u32::from_le_bytes([ph[0], ph[1], ph[2], ph[3]]) != PT_INTERP {
            continue;
        }
        let (at, size) = (le64(&ph, 8), le64(&ph, 32));
        if size == 0 || size > 4096 {
            return Err(bad("a loader name that does not read"));
        }
        f.seek(SeekFrom::Start(at))?;
        let mut name = vec![0u8; size as usize];
        f.read_exact(&mut name)?;
        let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
        let name = std::str::from_utf8(&name[..end]).map_err(|_| bad("a loader name that is not UTF-8"))?;
        return Ok(Some(PathBuf::from(name)));
    }
    Ok(None)
}

/// A program file still held open for writing a moment ago, by a program
/// another thread was starting (Linux: `ETXTBSY`): tried again.
fn text_busy(e: &io::Error) -> bool {
    #[cfg(unix)]
    {
        e.raw_os_error() == Some(libc::ETXTBSY)
    }
    #[cfg(not(unix))]
    {
        let _ = e;
        false
    }
}

/// Starts `cmd`, tried again for a moment while its program file is busy ([text_busy]).
fn spawn_retrying(cmd: &mut std::process::Command) -> io::Result<std::process::Child> {
    let mut tries = 0;
    loop {
        match cmd.spawn() {
            Err(e) if text_busy(&e) && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            started => return started,
        }
    }
}

/// What `child` wrote, once it ended within `limit`; after that it is stopped.
fn output_within(child: std::process::Child, limit: Duration) -> io::Result<std::process::Output> {
    let pid = child.id();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    match rx.recv_timeout(limit) {
        Ok(out) => out,
        Err(_) => {
            #[cfg(unix)]
            {
                if let Ok(pid) = libc::pid_t::try_from(pid) {
                    // SAFETY: only a signal to the process started above, which
                    // is not reaped yet (its thread still waits for it).
                    unsafe { libc::kill(pid, libc::SIGKILL) };
                }
            }
            #[cfg(not(unix))]
            let _ = pid;
            Err(io::Error::new(io::ErrorKind::TimedOut, format!("no answer within {} s", limit.as_secs())))
        }
    }
}

/// The new Bageo `exe` can start on this computer: the loader it names
/// lists the libraries it needs (`--list`; nothing of Bageo runs) and finds
/// each, in a version this system has. A program that names no loader needs
/// none. Why not, when it cannot.
fn loads(exe: &Path) -> Result<(), String> {
    let name = exe.file_name().map_or_else(|| exe.display().to_string(), |n| n.to_string_lossy().into_owned());
    let Some(interp) = elf_interp(exe).map_err(|e| format!("the new {name} does not read ({e})"))? else { return Ok(()) };
    if !interp.is_absolute() {
        return Err(format!("the new {name} names a loader that is not a whole path ({})", interp.display()));
    }
    // The system's loader is often a link: followed.
    if !std::fs::metadata(&interp).is_ok_and(|m| m.is_file()) {
        return Err(format!("the new {name} needs {}, which this computer does not have", interp.display()));
    }
    let mut cmd = std::process::Command::new(&interp);
    cmd.arg("--list").arg(exe).env_clear().env("LC_ALL", "C");
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let out = spawn_retrying(&mut cmd).and_then(|c| output_within(c, LOAD_TIMEOUT)).map_err(|e| format!("the loader of the new {name} did not answer ({e})"))?;
    let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if let Some(line) = text.lines().find(|l| l.contains("not found")) {
        return Err(format!("the new {name} cannot start on this computer: {}", line.trim()));
    }
    if !out.status.success() {
        let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
        return Err(format!("the new {name} cannot start on this computer ({}): {first}", out.status));
    }
    Ok(())
}

/// Whether the Linux archive in `dir` updates itself: a processor a release
/// is built for and a folder that can be written.
fn offer_for(dir: &Path, arch: &str) -> Offer {
    if tar_arch(arch).is_none() {
        Offer::No
    } else if writable(dir) {
        Offer::Yes
    } else {
        Offer::NotWritable
    }
}

/// [offer_for] the folder of the Bageo that runs.
pub(super) fn offer_here() -> Offer {
    match std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        Some(dir) => offer_for(dir, std::env::consts::ARCH),
        None => Offer::No,
    }
}

/// At a check ([crate::updates]): the version whose signed checksum list
/// (the latest release's, checked as for an update, nothing remembered)
/// names an archive for `arch`. None when it names none or there is no
/// program key; why, when the list or its signature cannot be used.
pub(super) async fn listed(client: &reqwest::Client, src: &Source, arch: &str, now: i64) -> Result<Option<String>, String> {
    let kept = crate::update_trust::load(&src.trust_file()).map_err(|e| e.to_string())?;
    if src.program_keys(kept.statement()).is_empty() {
        return Ok(None);
    }
    let (raw, sig, _) = fetch_sums(client, src).await.map_err(|Stop(_, why)| why)?;
    match check_sums(src, &kept, &raw, &sig, now, &|t: &str| tar_in_sums(t, arch)) {
        Ok((version, _, _)) => Ok(Some(version)),
        Err(Stop(Outcome::Failed, why)) => {
            tracing::info!("update check: no Linux archive for this computer in the latest release ({why})");
            Ok(None)
        }
        Err(Stop(_, why)) => Err(why),
    }
}

/// How Bageo starts again: as it was started.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Restart {
    /// The program's whole path, read before the swap.
    pub(super) exe: PathBuf,
    /// What it was started as (`argv[0]`).
    pub(super) arg0: OsString,
    pub(super) args: Vec<OsString>,
    pub(super) env: Vec<(OsString, OsString)>,
    pub(super) cwd: PathBuf,
}

/// The environment holds keys: never written out.
impl std::fmt::Debug for Restart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Restart").field("exe", &self.exe).field("arg0", &self.arg0).field("args", &self.args.len()).field("env", &self.env.len()).field("cwd", &self.cwd).finish()
    }
}

impl Restart {
    /// This process, as it was started: its program (read now, before
    /// anything is swapped), arguments, environment and working folder.
    fn of_this(exe: PathBuf) -> Self {
        let mut args = std::env::args_os();
        let arg0 = args.next().unwrap_or_else(|| exe.clone().into_os_string());
        Restart { exe, arg0, args: args.collect(), env: std::env::vars_os().collect(), cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")) }
    }

    /// The program to start: nothing of this process's environment but what it was started with.
    fn command(&self) -> std::process::Command {
        let mut cmd = std::process::Command::new(&self.exe);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.arg0(&self.arg0);
        }
        cmd.args(&self.args).env_clear().envs(self.env.iter().map(|(k, v)| (k, v))).current_dir(&self.cwd);
        cmd
    }
}

/// This process becomes the program [Restart] names; only an error comes
/// back. A program file busy a moment ([text_busy]) is tried again.
#[cfg(unix)]
fn restart(r: &Restart) -> io::Error {
    use std::os::unix::process::CommandExt;
    let mut tries = 0;
    loop {
        let e = r.command().exec();
        if !text_busy(&e) || tries >= 20 {
            return e;
        }
        tries += 1;
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(not(unix))]
fn restart(_r: &Restart) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, "only Linux starts itself again")
}

/// What Bageo does once it has stopped listening ([super::leave]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    /// The program folder.
    pub(super) install: PathBuf,
    /// The new version, unpacked in [WORK_DIR].
    pub(super) stage: PathBuf,
    /// Each file of `stage` (relative to it) with its SHA-256 as it was
    /// unpacked ([verify_stage]).
    pub(super) files: BTreeMap<PathBuf, String>,
    /// `{data}/updates`.
    pub(super) updates: PathBuf,
    /// Names at the top of the program folder never touched ([keep_names]).
    pub(super) keep: Vec<OsString>,
    pub(super) version: String,
    pub(super) restart: Restart,
}

/// Who presses, on this computer.
pub(super) struct Here {
    pub(super) password_set: bool,
    /// `std::env::consts::ARCH`.
    pub(super) arch: &'static str,
    /// How Bageo starts again; its program is Bageo in the program folder.
    pub(super) restart: Restart,
}

/// [KEEP], and the data folder's first name when it is in the program folder.
fn keep_names(install: &Path, data_dir: &Path) -> Vec<OsString> {
    let mut keep: Vec<OsString> = KEEP.iter().map(OsString::from).collect();
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if let Ok(rest) = real(data_dir).strip_prefix(real(install)) {
        if let Some(first) = rest.components().next() {
            let first = first.as_os_str().to_os_string();
            if !keep.contains(&first) {
                keep.push(first);
            }
        }
    }
    keep
}

/// What is wrong with an archive: one line for the log.
fn bad(why: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.into())
}

/// One 512-byte block; false at the end of the stream.
fn read_block(r: &mut impl Read, block: &mut [u8; 512]) -> io::Result<bool> {
    let mut got = 0;
    while got < block.len() {
        match r.read(&mut block[got..]) {
            Ok(0) if got == 0 => return Ok(false),
            Ok(0) => return Err(bad("the archive is cut off")),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

/// A number of a header: octal, ended by a NUL or a space. Base-256 (a
/// file of 8 GB or more) is refused.
fn octal(field: &[u8]) -> io::Result<u64> {
    if field.first().is_some_and(|b| b & 0x80 != 0) {
        return Err(bad("a size in base-256"));
    }
    let digits: Vec<u8> = field.iter().copied().skip_while(|b| *b == b' ').take_while(|b| *b != 0 && *b != b' ').collect();
    if digits.is_empty() {
        return Ok(0);
    }
    digits.iter().try_fold(0u64, |n, b| match b {
        b'0'..=b'7' => n.checked_mul(8).map(|n| n + u64::from(b - b'0')).ok_or_else(|| bad("a number too large")),
        _ => Err(bad("a number that is not octal")),
    })
}

/// The header's checksum is its own (its field counted as spaces).
fn checksum_ok(block: &[u8; 512]) -> bool {
    let sum: u64 = block.iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { u64::from(b' ') } else { u64::from(*b) }).sum();
    octal(&block[148..156]).is_ok_and(|want| want == sum)
}

/// A NUL-ended text field.
fn text(field: &[u8]) -> io::Result<String> {
    let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    String::from_utf8(field[..end].to_vec()).map_err(|_| bad("a name that is not UTF-8"))
}

/// The name a header gives: POSIX `ustar` puts its prefix before it.
fn header_name(block: &[u8; 512]) -> io::Result<String> {
    let name = text(&block[0..100])?;
    if &block[257..263] == b"ustar\0" {
        let prefix = text(&block[345..500])?;
        if !prefix.is_empty() {
            return Ok(format!("{prefix}/{name}"));
        }
    }
    Ok(name)
}

/// `size` bytes of an entry, then its padding to 512.
fn read_data(r: &mut impl Read, size: u64) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let got = r.by_ref().take(size).read_to_end(&mut out)?;
    if got as u64 != size {
        return Err(bad("the archive is cut off"));
    }
    skip(r, pad(size))?;
    Ok(out)
}

fn pad(size: u64) -> u64 {
    (512 - size % 512) % 512
}

fn skip(r: &mut impl Read, n: u64) -> io::Result<()> {
    let got = io::copy(&mut r.by_ref().take(n), &mut io::sink())?;
    if got != n {
        return Err(bad("the archive is cut off"));
    }
    Ok(())
}

/// The `path` and `size` of a pax header (`<len> <key>=<value>\n` records).
fn pax(data: &[u8]) -> io::Result<(Option<String>, Option<u64>)> {
    let (mut path, mut size) = (None, None);
    let mut rest = data;
    while !rest.is_empty() {
        let sp = rest.iter().position(|b| *b == b' ').ok_or_else(|| bad("a pax record without its length"))?;
        let len: usize = std::str::from_utf8(&rest[..sp]).ok().and_then(|s| s.parse().ok()).ok_or_else(|| bad("a pax record's length"))?;
        if len <= sp + 1 || len > rest.len() || rest[len - 1] != b'\n' {
            return Err(bad("a pax record's length"));
        }
        let record = &rest[sp + 1..len - 1];
        if let Some(v) = record.strip_prefix(b"path=") {
            path = Some(String::from_utf8(v.to_vec()).map_err(|_| bad("a name that is not UTF-8"))?);
        } else if let Some(v) = record.strip_prefix(b"size=") {
            size = Some(std::str::from_utf8(v).ok().and_then(|s| s.parse().ok()).ok_or_else(|| bad("a pax size"))?);
        }
        rest = &rest[len..];
    }
    Ok((path, size))
}

/// Where an entry named `name` goes inside the archive's one folder `top`:
/// None for `top` itself. A whole path, `..`, a name outside `top`, a
/// control character or a backslash is refused.
fn inside(name: &str, top: &str) -> io::Result<Option<PathBuf>> {
    if name.starts_with('/') || name.contains('\\') || name.chars().any(char::is_control) {
        return Err(bad(format!("a path that is not plain: {name:?}")));
    }
    let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    if parts.contains(&"..") {
        return Err(bad(format!("a path that leads out: {name:?}")));
    }
    if parts.first() != Some(&top) {
        return Err(bad(format!("a path outside {top}: {name:?}")));
    }
    if parts.len() > MAX_DEPTH || parts.iter().any(|p| p.len() > MAX_NAME) {
        return Err(bad(format!("a path too deep or a name too long: {name:?}")));
    }
    Ok((parts.len() > 1).then(|| parts[1..].iter().collect()))
}

/// Makes a new file at `path` (never over one), runnable when `mode` says so.
fn new_file(path: &Path, mode: u64) -> io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(if mode & 0o111 != 0 { 0o755 } else { 0o644 });
    }
    #[cfg(not(unix))]
    let _ = mode;
    o.open(path)
}

/// Writes to a file and keeps the SHA-256 of what was written.
struct Hashing {
    file: std::fs::File,
    sha: Sha256,
}

impl io::Write for Hashing {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.file.write(buf)?;
        self.sha.update(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Unpacks the gzip'd tar `archive` into `into` (a new, empty folder): the
/// contents of its one folder `top`, files and folders only ([unpack_from]).
/// Each file unpacked (relative to `into`) with its SHA-256.
pub(super) fn unpack(archive: &Path, into: &Path, top: &str, lim: &Limits) -> io::Result<BTreeMap<PathBuf, String>> {
    let f = std::fs::File::open(archive)?;
    unpack_from(&mut flate2::read::GzDecoder::new(io::BufReader::new(f)), into, top, lim)
}

/// [unpack], from a tar stream. Only files and folders inside `top`, each
/// one made new (a name given twice stops it); links, devices and anything
/// else stop it, and so does a file or the whole larger than `lim`. What
/// was unpacked stays for the caller to remove.
fn unpack_from(r: &mut impl Read, into: &Path, top: &str, lim: &Limits) -> io::Result<BTreeMap<PathBuf, String>> {
    let mut block = [0u8; 512];
    let (mut entries, mut total) = (0usize, 0u64);
    let mut files = BTreeMap::new();
    let (mut long_name, mut pax_path, mut pax_size): (Option<String>, Option<String>, Option<u64>) = (None, None, None);
    loop {
        if !read_block(r, &mut block)? {
            return Err(bad("the archive ends without its end"));
        }
        if block.iter().all(|b| *b == 0) {
            return if total == 0 { Err(bad("the archive has no file")) } else { Ok(files) };
        }
        entries += 1;
        if entries > lim.entries {
            return Err(bad(format!("more than {} entries", lim.entries)));
        }
        if !checksum_ok(&block) {
            return Err(bad("a header does not check out"));
        }
        let flag = block[156];
        let size = match flag {
            b'x' | b'g' | b'L' => octal(&block[124..136])?,
            _ => pax_size.take().map_or_else(|| octal(&block[124..136]), Ok)?,
        };
        match flag {
            b'x' | b'g' | b'L' => {
                if size > MAX_META {
                    return Err(bad("a header larger than it can be"));
                }
                let data = read_data(r, size)?;
                if flag == b'x' {
                    (pax_path, pax_size) = pax(&data)?;
                } else if flag == b'L' {
                    long_name = Some(text(&data)?);
                }
                continue;
            }
            _ => {}
        }
        let name = match (pax_path.take(), long_name.take()) {
            (Some(p), _) | (None, Some(p)) => p,
            (None, None) => header_name(&block)?,
        };
        let rel = inside(&name, top)?;
        match (flag, rel) {
            (b'5', rel) => {
                if let Some(rel) = rel {
                    std::fs::create_dir_all(into.join(rel))?;
                }
                skip(r, size + pad(size))?;
            }
            (b'0' | 0 | b'7', Some(rel)) => {
                if size > lim.file {
                    return Err(bad(format!("{name}: larger than {} bytes", lim.file)));
                }
                total = total.saturating_add(size);
                if total > lim.total {
                    return Err(bad(format!("more than {} bytes in all", lim.total)));
                }
                let path = into.join(&rel);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let mut out = Hashing { file: new_file(&path, octal(&block[100..108])?)?, sha: Sha256::new() };
                let got = io::copy(&mut r.by_ref().take(size), &mut out)?;
                if got != size {
                    return Err(bad("the archive is cut off"));
                }
                out.file.sync_all()?;
                files.insert(rel, format!("{:x}", out.sha.finalize()));
                skip(r, pad(size))?;
            }
            (b'1' | b'2', _) => return Err(bad(format!("a link: {name:?}"))),
            (b'0' | 0 | b'7', None) => return Err(bad(format!("a file in place of {top}"))),
            (other, _) => return Err(bad(format!("an entry that is not a file or a folder ({:?}): {name:?}", other as char))),
        }
    }
}

/// The new version holds Bageo for this processor (`exe`, by the name of
/// the one that runs), `start.sh` and `assets`, none of them a link.
fn check_stage(stage: &Path, exe: &str, arch: &str) -> Result<(), String> {
    let is = |name: &str, dir: bool| std::fs::symlink_metadata(stage.join(name)).is_ok_and(|m| if dir { m.is_dir() } else { m.is_file() });
    if !is(exe, false) {
        return Err(format!("the new version has no {exe}"));
    }
    if !runs_here(&stage.join(exe), arch) {
        return Err(format!("the new {exe} is not a program for linux-{arch}"));
    }
    if !is(START_SH, false) || !is(ASSETS, true) {
        return Err(format!("the new version has no {START_SH} or {ASSETS}"));
    }
    Ok(())
}

/// A folder the swap renames in that cannot be written: the program folder,
/// or one of its folders the new version has files for (kept names left out).
fn not_writable_in(install: &Path, stage: &Path, keep: &[OsString]) -> Option<PathBuf> {
    fn walk(install: &Path, stage: &Path, rel: &Path) -> Option<PathBuf> {
        let dir = install.join(rel);
        if !writable(&dir) {
            return Some(dir);
        }
        for e in std::fs::read_dir(stage.join(rel)).ok()?.flatten() {
            let r = rel.join(e.file_name());
            let both_dirs = e.file_type().is_ok_and(|t| t.is_dir()) && std::fs::symlink_metadata(install.join(&r)).is_ok_and(|m| m.is_dir());
            if both_dirs {
                if let Some(d) = walk(install, stage, &r) {
                    return Some(d);
                }
            }
        }
        None
    }
    if !writable(install) {
        return Some(install.to_path_buf());
    }
    for e in std::fs::read_dir(stage).ok()?.flatten() {
        let name = e.file_name();
        if keep.contains(&name) || !e.file_type().is_ok_and(|t| t.is_dir()) || !std::fs::symlink_metadata(install.join(&name)).is_ok_and(|m| m.is_dir()) {
            continue;
        }
        if let Some(d) = walk(install, stage, Path::new(&name)) {
            return Some(d);
        }
    }
    None
}

/// One step of a swap, noted in [JOURNAL] before it is made.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    /// What was at the path is kept in `old` (a file: a second name for it,
    /// so the path is never empty; anything else: moved).
    Keep(PathBuf),
    /// The new version's entry took the path.
    Put(PathBuf),
}

/// The process that swaps, told apart from a later one given the same
/// number: the system's boot and when the process started (Linux; empty
/// and 0 where there is none to read).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Owner {
    pid: u32,
    boot: String,
    start: u64,
}

impl Owner {
    fn of(pid: u32) -> Self {
        let boot = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").map(|s| s.trim().to_string()).unwrap_or_default();
        // The 22nd field of `/proc/<pid>/stat`, after the name in brackets.
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        let start = stat.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().nth(19)).and_then(|s| s.parse().ok()).unwrap_or(0);
        Owner { pid, boot, start }
    }

    fn this() -> Self {
        Owner::of(std::process::id())
    }

    fn line(&self) -> String {
        format!("pid\t{}\t{}\t{}", self.pid, self.boot, self.start)
    }

    fn parse(line: &str) -> Option<Self> {
        let mut f = line.split('\t');
        if f.next()? != "pid" {
            return None;
        }
        let owner = Owner { pid: f.next()?.parse().ok()?, boot: f.next()?.to_string(), start: f.next()?.parse().ok()? };
        f.next().is_none().then_some(owner)
    }
}

/// A file or folder of this user (the effective one).
#[cfg(unix)]
fn owned(m: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid only reads this process's user.
    m.uid() == unsafe { libc::geteuid() }
}

#[cfg(not(unix))]
fn owned(_m: &std::fs::Metadata) -> bool {
    true
}

/// A folder (no link) of this user that nobody else can write into.
#[cfg(unix)]
fn trusted_dir(m: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    m.file_type().is_dir() && owned(m) && m.mode() & 0o022 == 0
}

#[cfg(not(unix))]
fn trusted_dir(m: &std::fs::Metadata) -> bool {
    m.file_type().is_dir()
}

/// A new folder only this user can enter (0700).
fn make_private_dir(p: &Path) -> io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(p)
}

/// Makes [WORK_DIR] Bageo's own before anything goes in it: a folder of
/// this user only it can enter (0700). A link or a file there goes (the
/// link itself, never what it points to), and so does a folder others
/// could write into, with all in it; another user's folder is refused.
fn own_work_dir(work: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(work) {
        Ok(m) if trusted_dir(&m) => {}
        Ok(m) if m.file_type().is_dir() && !owned(&m) => return Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} is another user's", work.display()))),
        Ok(_) => {
            clear_path(work)?;
            make_private_dir(work)?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => make_private_dir(work)?,
        Err(e) => return Err(e),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if std::fs::symlink_metadata(work)?.mode() & 0o777 != 0o700 {
            std::fs::set_permissions(work, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    if std::fs::symlink_metadata(work).is_ok_and(|m| trusted_dir(&m)) {
        Ok(())
    } else {
        Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} cannot be made Bageo's own", work.display())))
    }
}

/// [WORK_DIR] of `install` is a folder Bageo can trust ([trusted_dir]).
fn work_trusted(install: &Path) -> bool {
    std::fs::symlink_metadata(install.join(WORK_DIR)).is_ok_and(|m| trusted_dir(&m))
}

/// Removes the new version unpacked at `stage`, only while the folder it is
/// in is Bageo's own ([trusted_dir]): never through a link put in its place.
pub(super) fn clear_stage(stage: &Path) -> io::Result<()> {
    match stage.parent().map(std::fs::symlink_metadata) {
        Some(Ok(m)) if trusted_dir(&m) => clear_path(stage),
        Some(Err(e)) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        _ => Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} is not in Bageo's own folder", stage.display()))),
    }
}

/// Makes sure what was written to `dir` (a new name in it) is on the disk.
#[cfg(unix)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    std::fs::File::open(dir)?.sync_all()
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
thread_local! {
    /// How often a [Journal] was put on the disk (tests).
    static SYNCS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// [JOURNAL]: this process ([Owner]), then one step a line, each on the disk
/// before its step is made. Only this user can read or write it (0600).
struct Journal(std::fs::File);

impl Journal {
    fn create(path: &Path) -> io::Result<Self> {
        let _ = std::fs::remove_file(path);
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let mut j = Journal(o.open(path)?);
        writeln!(j.0, "{}", Owner::this().line())?;
        j.sync()?;
        if let Some(dir) = path.parent() {
            sync_dir(dir)?;
        }
        Ok(j)
    }

    fn sync(&mut self) -> io::Result<()> {
        self.0.sync_data()?;
        #[cfg(test)]
        SYNCS.with(|s| s.set(s.get() + 1));
        Ok(())
    }

    fn note(&mut self, step: &Step) -> io::Result<()> {
        let (k, rel) = match step {
            Step::Keep(r) => ("keep", r),
            Step::Put(r) => ("put", r),
        };
        let rel = rel.to_str().ok_or_else(|| bad("a name that is not UTF-8"))?;
        writeln!(self.0, "{k}\t{rel}")?;
        self.sync()
    }
}

/// `rel` names something inside a folder: names only (no whole path, `..`,
/// `.` or empty part).
fn plain_rel(rel: &Path) -> bool {
    let Some(s) = rel.to_str() else { return false };
    !s.is_empty() && !s.contains('\0') && s.split('/').all(|p| !p.is_empty() && p != "." && p != "..") && rel.components().all(|c| matches!(c, Component::Normal(_)))
}

/// The process and the steps a journal names. Only a plain file of this
/// user (never through a link), up to [MAX_JOURNAL_BYTES], whose every
/// path is [plain_rel]; anything else is an error and nothing is put back
/// from it. A last line cut short (no line end): its step was not made.
fn read_journal(path: &Path) -> io::Result<(Owner, Vec<Step>)> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(libc::O_NOFOLLOW);
    }
    let f = o.open(path)?;
    let m = f.metadata()?;
    if !m.is_file() || !owned(&m) {
        return Err(bad("the swap's note is not a file of this user"));
    }
    if m.len() > MAX_JOURNAL_BYTES {
        return Err(bad("the swap's note is larger than it can be"));
    }
    let mut text = String::new();
    f.take(MAX_JOURNAL_BYTES + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_JOURNAL_BYTES {
        return Err(bad("the swap's note is larger than it can be"));
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    lines.pop();
    let mut lines = lines.into_iter();
    let owner = lines.next().and_then(Owner::parse).ok_or_else(|| bad("the swap's note does not read"))?;
    let steps = lines
        .map(|l| {
            let (k, r) = l.split_once('\t').ok_or_else(|| bad(format!("a line of the swap's note that does not read: {l:?}")))?;
            let r = PathBuf::from(r);
            if !plain_rel(&r) {
                return Err(bad(format!("a path in the swap's note that is not plain: {r:?}")));
            }
            match k {
                "keep" => Ok(Step::Keep(r)),
                "put" => Ok(Step::Put(r)),
                _ => Err(bad(format!("a line of the swap's note that does not read: {l:?}"))),
            }
        })
        .collect::<io::Result<Vec<_>>>()?;
    Ok((owner, steps))
}

/// Where the swap keeps its files: `new`, `old` and the journal.
struct Work {
    install: PathBuf,
    stage: PathBuf,
    old: PathBuf,
    journal: PathBuf,
}

impl Work {
    fn of(install: &Path, stage: &Path) -> Self {
        let work = install.join(WORK_DIR);
        Work { install: install.to_path_buf(), stage: stage.to_path_buf(), old: work.join(OLD_DIR), journal: work.join(JOURNAL) }
    }
}

fn there(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok()
}

fn is_real_dir(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

/// Two names of one file (neither a link).
#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    matches!((std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)), (Ok(a), Ok(b)) if a.is_file() && b.is_file() && a.dev() == b.dev() && a.ino() == b.ino())
}

#[cfg(not(unix))]
fn same_file(_a: &Path, _b: &Path) -> bool {
    false
}

/// The stage holds exactly the files `files` names, each a plain file (no
/// link, one name) with the SHA-256 it was unpacked with, and nothing but
/// folders besides: what is put in place is what was checked.
fn verify_stage(stage: &Path, files: &BTreeMap<PathBuf, String>) -> Result<(), String> {
    fn walk(stage: &Path, rel: &Path, files: &BTreeMap<PathBuf, String>, seen: &mut usize) -> Result<(), String> {
        let rd = std::fs::read_dir(stage.join(rel)).map_err(|e| format!("{}: {e}", stage.join(rel).display()))?;
        for e in rd {
            let e = e.map_err(|e| e.to_string())?;
            let r = rel.join(e.file_name());
            let m = std::fs::symlink_metadata(e.path()).map_err(|e| format!("{}: {e}", r.display()))?;
            if m.file_type().is_dir() {
                walk(stage, &r, files, seen)?;
                continue;
            }
            if !m.file_type().is_file() {
                return Err(format!("{} is a link or not a file", r.display()));
            }
            let Some(want) = files.get(&r) else { return Err(format!("{} was not unpacked by Bageo", r.display())) };
            let mut o = std::fs::OpenOptions::new();
            o.read(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                o.custom_flags(libc::O_NOFOLLOW);
            }
            let mut f = o.open(e.path()).map_err(|e| format!("{}: {e}", r.display()))?;
            let m = f.metadata().map_err(|e| format!("{}: {e}", r.display()))?;
            #[cfg(unix)]
            let names = {
                use std::os::unix::fs::MetadataExt;
                m.nlink()
            };
            #[cfg(not(unix))]
            let names = 1u64;
            if !m.is_file() || names != 1 {
                return Err(format!("{} is not a file with one name", r.display()));
            }
            let mut sha = Sha256::new();
            let mut buf = vec![0u8; 1 << 16];
            loop {
                match f.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => sha.update(&buf[..n]),
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(format!("{}: {e}", r.display())),
                }
            }
            if format!("{:x}", sha.finalize()) != *want {
                return Err(format!("{} changed since it was unpacked", r.display()));
            }
            *seen += 1;
        }
        Ok(())
    }
    let mut seen = 0;
    walk(stage, Path::new(""), files, &mut seen)?;
    if seen != files.len() {
        return Err(format!("{} of the {} files unpacked are gone", files.len() - seen, files.len()));
    }
    Ok(())
}

/// Puts the new version in place, step by step ([Step]), into `steps`.
/// `stop_after` (tests): that many steps, then stop as a computer that went
/// off would, the journal left as it is.
fn swap_steps(w: &Work, keep: &[OsString], stop_after: Option<usize>, steps: &mut Vec<Step>) -> io::Result<()> {
    fn walk(w: &Work, rel: &Path, keep: &[OsString], j: &mut Journal, steps: &mut Vec<Step>, stop_after: Option<usize>) -> io::Result<()> {
        let mut names: Vec<OsString> = std::fs::read_dir(w.stage.join(rel))?.map(|e| e.map(|e| e.file_name())).collect::<io::Result<_>>()?;
        names.sort();
        for name in names {
            if rel.as_os_str().is_empty() && keep.contains(&name) {
                continue;
            }
            let r = rel.join(&name);
            let (new, target, old) = (w.stage.join(&r), w.install.join(&r), w.old.join(&r));
            if is_real_dir(&new) && is_real_dir(&target) {
                walk(w, &r, keep, j, steps, stop_after)?;
                continue;
            }
            let mut step = |s: Step, f: &dyn Fn() -> io::Result<()>| -> io::Result<()> {
                if stop_after.is_some_and(|n| steps.len() >= n) {
                    return Err(io::Error::new(io::ErrorKind::Interrupted, "stopped (test)"));
                }
                j.note(&s)?;
                f()?;
                steps.push(s);
                Ok(())
            };
            if there(&target) {
                step(Step::Keep(r.clone()), &|| {
                    if let Some(p) = old.parent() {
                        std::fs::create_dir_all(p)?;
                    }
                    // A file keeps its place until the new one is renamed over it.
                    let is_file = std::fs::symlink_metadata(&target).is_ok_and(|m| m.is_file());
                    if is_file && !is_real_dir(&new) && std::fs::hard_link(&target, &old).is_ok() {
                        return Ok(());
                    }
                    std::fs::rename(&target, &old)
                })?;
            }
            step(Step::Put(r.clone()), &|| std::fs::rename(&new, &target))?;
        }
        Ok(())
    }
    clear_path(&w.old)?;
    make_private_dir(&w.old)?;
    let mut j = Journal::create(&w.journal)?;
    walk(w, Path::new(""), keep, &mut j, steps, stop_after)?;
    j.0.sync_all()?;
    Ok(())
}

/// The folders on the way to `rel` under `root`, as far as they are there,
/// are folders and no link: what is put back or removed stays in `root`.
fn no_link_under(root: &Path, rel: &Path) -> bool {
    let mut at = root.to_path_buf();
    for c in rel.parent().map(Path::components).into_iter().flatten() {
        at.push(c);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if !m.file_type().is_dir() => return false,
            Ok(_) => {}
            Err(_) => return true,
        }
    }
    true
}

/// Undoes `steps` (as far as each was made), last first: a new entry goes
/// unless the old one is renamed back over it; what was kept goes back.
/// A step whose path is not [plain_rel], or leads through a link
/// ([no_link_under]), is left as it is. Every step is tried; the first
/// error is returned.
fn roll_back(w: &Work, steps: &[Step]) -> io::Result<()> {
    let mut first = Ok(());
    for s in steps.iter().rev() {
        let r = match s {
            Step::Keep(r) | Step::Put(r) => r,
        };
        if !plain_rel(r) || ![&w.install, &w.old, &w.stage].iter().all(|root| no_link_under(root, r)) {
            tracing::error!("program update: {} is not put back: its path is not plain or leads through a link", r.display());
            if first.is_ok() {
                first = Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("{} leads through a link", r.display())));
            }
            continue;
        }
        let done = match s {
            // Not made while the new entry is still in `new`.
            Step::Put(r) if there(&w.stage.join(r)) || there(&w.old.join(r)) => Ok(()),
            Step::Put(r) => clear_path(&w.install.join(r)),
            Step::Keep(r) => {
                let (from, to) = (w.old.join(r), w.install.join(r));
                if !there(&from) {
                    Ok(())
                } else if same_file(&from, &to) {
                    // Kept as a second name and never replaced.
                    std::fs::remove_file(&from)
                } else if there(&to) && (is_real_dir(&to) || is_real_dir(&from)) {
                    clear_path(&to).and_then(|_| std::fs::rename(&from, &to))
                } else {
                    std::fs::rename(&from, &to)
                }
            }
        };
        if let (Err(e), true) = (done, first.is_ok()) {
            first = Err(e);
        }
    }
    first
}

/// Puts the new version in place; when a step fails, every step made goes
/// back and the error comes back. Done: the journal and `new` are gone, the
/// steps are returned (to put them back when the new Bageo does not start).
fn swap(w: &Work, keep: &[OsString]) -> io::Result<Vec<Step>> {
    let mut steps = Vec::new();
    let done = swap_steps(w, keep, None, &mut steps);
    if let Err(e) = &done {
        tracing::warn!("program update: a step of the swap failed ({e}); the {} made go back", steps.len());
        if let Err(back) = roll_back(w, &steps) {
            // Its note stays: the next start puts back what it can
            // ([clear_at_start]), and no update writes over it ([run]).
            tracing::error!("program update: the files from before did not all go back ({back}); the swap's note is kept");
            return done.map(|()| steps);
        }
    }
    let _ = std::fs::remove_file(&w.journal);
    let _ = clear_stage(&w.stage);
    done.map(|()| steps)
}

/// The update to `p.version` ends without it: the new version and
/// `pending.json` go, and [ENDED_FILE] says why (`why`).
fn give_up(p: &Plan, why: Outcome) {
    // A swap's note left (not all put back): what it names stays for the next start.
    if !there(&p.install.join(WORK_DIR).join(JOURNAL)) {
        let _ = clear_stage(&p.stage);
    }
    let _ = std::fs::remove_file(p.updates.join(PENDING_FILE));
    note_ended(&p.updates, &p.version, why);
}

/// Notes in `updates` that the update to `to` ended without it, and why
/// ([Outcome::code]): the page that waits for the new version says so.
pub(super) fn note_ended(updates: &Path, to: &str, why: Outcome) {
    let path = updates.join(ENDED_FILE);
    let _ = std::fs::remove_file(&path);
    let body = serde_json::json!({ "to": to, "result": why.code() }).to_string();
    let written = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).and_then(|mut f| f.write_all(body.as_bytes()));
    if let Err(e) = written {
        tracing::warn!("program update: cannot write {ENDED_FILE} ({e})");
    }
}

/// [note_ended]: the version and why, when it reads.
pub(super) fn ended(updates: &Path) -> Option<(String, String)> {
    let path = updates.join(ENDED_FILE);
    let m = std::fs::symlink_metadata(&path).ok()?;
    if !m.is_file() || m.len() > MAX_ENDED_BYTES {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
    Some((v["to"].as_str()?.to_string(), v["result"].as_str()?.to_string()))
}

/// Before Bageo starts again ([swap_and_restart]): [WORK_DIR] still Bageo's
/// own with no other swap noted, the new version exactly as it was
/// unpacked ([verify_stage]), then the swap ([swap]). The steps made; when
/// anything is wrong nothing is replaced (or all is put back), the update
/// is given up ([give_up]) and why comes back.
fn put_in_place(p: &Plan) -> Result<Vec<Step>, Outcome> {
    let w = Work::of(&p.install, &p.stage);
    let ready = if !work_trusted(&p.install) {
        Err(format!("{} is not Bageo's own folder", p.install.join(WORK_DIR).display()))
    } else if there(&w.journal) {
        Err("another swap is noted".to_string())
    } else {
        verify_stage(&p.stage, &p.files)
    };
    let done = match ready {
        Err(why) => {
            tracing::warn!("program update: Bageo {} is not put in place ({why}); nothing was replaced", p.version);
            Err(Outcome::Failed)
        }
        Ok(()) => swap(&w, &p.keep).map_err(|e| {
            tracing::warn!("program update: Bageo {} could not be put in place ({e}); the version from before stays", p.version);
            if e.kind() == io::ErrorKind::PermissionDenied {
                Outcome::NotWritable
            } else {
                Outcome::Failed
            }
        }),
    };
    if let Err(why) = done {
        give_up(p, why);
    }
    done
}

/// Once Bageo has stopped listening for its update ([super::leave]): the
/// new version goes in place ([put_in_place]) and starts in this process.
/// When the swap fails, or the new Bageo cannot start, the version from
/// before is put back and starts again; when even that cannot start, Bageo
/// ends with an error (a service starts it again).
pub(super) fn swap_and_restart(p: &Plan) -> ! {
    if let Ok(steps) = put_in_place(p) {
        tracing::info!("program update: Bageo {} is in place; it starts now", p.version);
        let e = restart(&p.restart);
        tracing::error!("program update: Bageo {} did not start ({e}); the version from before goes back", p.version);
        if let Err(e) = roll_back(&Work::of(&p.install, &p.stage), &steps) {
            tracing::error!("program update: the files from before did not all go back ({e})");
        }
        give_up(p, Outcome::Failed);
    }
    let e = restart(&p.restart);
    tracing::error!("program update: Bageo could not start again ({e})");
    std::process::exit(1)
}

/// One press on Linux, start to end: the checks, the signed list, the
/// archive, the new version unpacked and checked, `pending.json`. `busy` is
/// asked before anything and again once the archive is in; [super::start]
/// asks once more before Bageo closes, and [super::leave] once more.
pub(super) async fn run<B: std::future::Future<Output = bool>>(here: &Here, src: &Source, place: &Place, now: i64, busy: impl Fn() -> B) -> (Answer, Option<Plan>) {
    let refuse = |o| (Answer::of(o), None);
    let install = place.app_dir.clone();
    let Some(arch) = tar_arch(here.arch) else { return refuse(Outcome::Unsupported) };
    let Some(exe) = here.restart.exe.file_name().and_then(|n| n.to_str()).map(str::to_string) else { return refuse(Outcome::Unsupported) };
    if !here.password_set {
        return refuse(Outcome::NoPassword);
    }
    if !src.is_program() {
        return refuse(Outcome::Unsigned);
    }
    if !writable(&install) {
        return refuse(Outcome::NotWritable);
    }
    if busy().await {
        return refuse(Outcome::BusyCall);
    }
    let Some(_one) = Running::take() else { return refuse(Outcome::Busy) };
    let updates = place.updates();
    if pending_fresh(&updates, now) {
        return refuse(Outcome::Busy);
    }
    let _ = std::fs::remove_file(updates.join(ENDED_FILE));
    let work = install.join(WORK_DIR);
    let stage = work.join(NEW_DIR);
    // A swap stopped halfway and not put back (its note does not read, or
    // its Bageo still runs): the version from before is in `old`, and
    // nothing writes over it or its note.
    if std::fs::symlink_metadata(&work).is_ok_and(|m| m.file_type().is_dir()) && there(&work.join(JOURNAL)) {
        tracing::warn!("program update: a swap was stopped before it ended and is not put back; {} is left as it is", work.display());
        return refuse(Outcome::Failed);
    }
    let keep = keep_names(&install, &place.data_dir);
    let result = async {
        let client = pack_update::client_with(DOWNLOAD_TIMEOUT).map_err(|e| stop(Outcome::Offline, format!("no HTTP client ({e})")))?;
        let signed = match tokio::time::timeout(SUMS_TIMEOUT, fetch_signed_with(&client, src, now, |t| tar_in_sums(t, arch))).await {
            Ok(r) => r?,
            Err(_) => return Err(stop(Outcome::Offline, format!("no answer within {} s", SUMS_TIMEOUT.as_secs()))),
        };
        let version = signed.version.clone();
        let archive = match tokio::time::timeout(DOWNLOAD_TIMEOUT, download(&client, src, &signed, place)).await {
            Ok(r) => r?,
            Err(_) => return Err(stop(Outcome::Offline, format!("the archive did not come within {} s", DOWNLOAD_TIMEOUT.as_secs()))),
        };
        let fail_after = |s: Stop| {
            let _ = std::fs::remove_file(&archive);
            let _ = std::fs::remove_file(updates.join(PENDING_FILE));
            let _ = clear_stage(&stage);
            s
        };
        if busy().await {
            return Err(fail_after(stop(Outcome::BusyCall, "a call began during the download")));
        }
        let size = std::fs::metadata(&archive).map(|m| m.len()).unwrap_or(place.max_bytes);
        if crate::backup::free_space(&install).is_some_and(|free| free < size.saturating_mul(4)) {
            return Err(fail_after(stop(Outcome::NoSpace, format!("{} bytes free needed in the program folder", size.saturating_mul(4)))));
        }
        let fresh = own_work_dir(&work).and_then(|_| clear_path(&stage)).and_then(|_| make_private_dir(&stage));
        fresh.map_err(|e| fail_after(stop(Outcome::Failed, format!("cannot make {}: {e}", stage.display()))))?;
        let top = signed.file.strip_suffix(".tar.gz").unwrap_or(&signed.file).to_string();
        let (from, into) = (archive.clone(), stage.clone());
        let unpacked = tokio::task::spawn_blocking(move || unpack(&from, &into, &top, &LIMITS)).await.unwrap_or_else(|e| Err(io::Error::other(e)));
        let _ = std::fs::remove_file(&archive);
        let files = unpacked.map_err(|e| fail_after(stop(Outcome::Failed, format!("the archive cannot be used: {e}"))))?;
        check_stage(&stage, &exe, arch).map_err(|e| fail_after(stop(Outcome::Failed, e)))?;
        let new_exe = stage.join(&exe);
        let loaded = tokio::task::spawn_blocking(move || loads(&new_exe)).await.unwrap_or_else(|e| Err(e.to_string()));
        loaded.map_err(|e| fail_after(stop(Outcome::Failed, e)))?;
        if let Some(dir) = not_writable_in(&install, &stage, &keep) {
            return Err(fail_after(stop(Outcome::NotWritable, format!("{} cannot be written", dir.display()))));
        }
        let pending = Pending { from: BAGEO_VERSION.into(), to: version.clone(), at: now, sha256: signed.sha256.clone(), file: signed.file.clone() };
        write_pending(&updates, &pending).map_err(|e| fail_after(stop(Outcome::Failed, format!("cannot write {PENDING_FILE}: {e}"))))?;
        Ok::<(String, BTreeMap<PathBuf, String>), Stop>((version, files))
    }
    .await;
    match result {
        Ok((version, files)) => {
            tracing::info!("program update: Bageo {version} is unpacked beside this one; Bageo closes and comes back as {version}");
            let plan = Plan { install, stage, files, updates, keep, version: version.clone(), restart: here.restart.clone() };
            (Answer { outcome: Outcome::Started, version: Some(version) }, Some(plan))
        }
        Err(Stop(outcome, why)) => {
            tracing::warn!("program update: {} ({why})", outcome.code());
            (Answer::of(outcome), None)
        }
    }
}

/// `POST /api/updates/apply` for `bageo@…` on the Linux archive.
pub(super) async fn start(state: &CallsState) -> (Answer, Option<Plan>) {
    let state = state.clone();
    let task = tokio::spawn(async move {
        // Read now, before anything is swapped: the program as it was started
        // (Linux adds " (deleted)" once its file was replaced by hand).
        let Ok(exe) = std::env::current_exe() else { return (Answer::of(Outcome::Unsupported), None) };
        let exe = exe.to_str().and_then(|s| s.strip_suffix(" (deleted)")).map(PathBuf::from).unwrap_or(exe);
        let app_dir = exe.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("/"));
        let here = Here { password_set: crate::updates::password_set(&state), arch: std::env::consts::ARCH, restart: Restart::of_this(exe) };
        let data_dir = std::path::absolute(&state.settings.calls_data_dir).unwrap_or_else(|_| PathBuf::from(&state.settings.calls_data_dir));
        let place = Place { data_dir, app_dir, max_bytes: MAX_SETUP_BYTES };
        let busy = || {
            let state = state.clone();
            async move { crate::calls_http::busy_with_calls(&state).await || super::dial_soon(&state) }
        };
        run(&here, &Source::program(), &place, chrono::Utc::now().timestamp(), busy).await
    });
    task.await.unwrap_or_else(|_| (Answer::of(Outcome::Failed), None))
}

/// The process that noted a swap still runs: a process of this user with
/// its number, started in this boot when it did ([Owner]). The system's
/// first process, or one of another user, is not a Bageo that swaps.
#[cfg(unix)]
fn alive(o: &Owner) -> bool {
    if o.pid <= 1 {
        return false;
    }
    let Ok(pid) = libc::pid_t::try_from(o.pid) else { return false };
    // SAFETY: signal 0 sends nothing; it only asks whether the process is
    // there and this user may signal it (another user's: EPERM, not ours).
    if unsafe { libc::kill(pid, 0) } != 0 {
        return false;
    }
    *o == Owner::of(o.pid)
}

#[cfg(not(unix))]
fn alive(_o: &Owner) -> bool {
    false
}

/// At start-up: a swap stopped halfway (its journal is there, its process
/// gone) is put back, so the version from before runs whole; the new
/// version unpacked goes unless an update was started a moment ago. The
/// version kept from before stays. A [WORK_DIR] that is not Bageo's own
/// ([trusted_dir]), a journal that does not read, or a swap not wholly put
/// back is left as it is (and no update starts over it, [run]).
pub(super) fn clear_at_start(data_dir: &Path, app_dir: &Path, now: i64) {
    let updates = data_dir.join(UPDATES_DIR);
    let work = app_dir.join(WORK_DIR);
    match std::fs::symlink_metadata(&work) {
        Ok(m) if trusted_dir(&m) => {}
        Ok(_) => {
            tracing::error!("program update: {} is not a folder of Bageo's own; it is left as it is", work.display());
            return;
        }
        Err(_) => return,
    }
    let w = Work::of(app_dir, &work.join(NEW_DIR));
    if there(&w.journal) {
        match read_journal(&w.journal) {
            Ok((o, _)) if o != Owner::this() && alive(&o) => return,
            Ok((_, steps)) => {
                let to = super::read_pending(&updates).map(|p| p.to).unwrap_or_default();
                match roll_back(&w, &steps) {
                    Ok(()) => {
                        tracing::warn!("program update: a swap was stopped halfway; the version from before is back");
                        let _ = std::fs::remove_file(&w.journal);
                        let _ = clear_stage(&w.stage);
                    }
                    Err(e) => tracing::error!("program update: a swap was stopped halfway and not all its files went back ({e}); its note and the files it names are left"),
                }
                let _ = std::fs::remove_file(updates.join(PENDING_FILE));
                note_ended(&updates, &to, Outcome::Failed);
                return;
            }
            Err(e) => tracing::error!("program update: the note of a swap does not read ({e}); nothing is put back from it and it is left as it is"),
        }
        return;
    }
    if !pending_fresh(&updates, now) {
        let _ = clear_stage(&w.stage);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack_update::tests::{tmp, Dir, Reply, Server};
    use crate::update_trust::{self, PROGRAM};
    use bageo_packs::signing::{self, new_seed, public_key_of, Seed, SIG2_SUFFIX};
    use sha2::{Digest, Sha256};
    use std::sync::Mutex;

    const LATEST_SUMS: &str = "/h4lo-void/bageo-call/releases/latest/download/SHA256SUMS.txt";
    const TAG: &str = "/h4lo-void/bageo-call/releases/download/v99.1.0/";
    const NEW: &str = "99.1.0";
    const SUMS_NAME: &str = super::super::SUMS_NAME;

    struct Key {
        seed: Seed,
        public: signing::PublicKey,
    }

    fn key() -> Key {
        let seed = new_seed().unwrap();
        Key { seed, public: public_key_of(&seed).unwrap() }
    }

    fn now() -> i64 {
        bageo_packs::util::now_secs()
    }

    fn sha(b: &[u8]) -> String {
        format!("{:x}", Sha256::digest(b))
    }

    /// A program for `arch` as far as [runs_here] looks.
    fn elf(arch: &str, tail: &str) -> Vec<u8> {
        let mut b = vec![0u8; 64];
        b[..4].copy_from_slice(b"\x7fELF");
        b[4] = 2;
        b[5] = 1;
        b[18..20].copy_from_slice(&elf_machine(arch).unwrap().to_le_bytes());
        b.extend_from_slice(tail.as_bytes());
        b
    }

    /// One tar header (ustar), its data and padding.
    fn entry(out: &mut Vec<u8>, name: &str, flag: u8, data: &[u8], link: &str, mode: u32) {
        let mut h = [0u8; 512];
        let n = name.as_bytes();
        assert!(n.len() <= 100, "{name}");
        h[..n.len()].copy_from_slice(n);
        h[100..108].copy_from_slice(format!("{mode:07o}\0").as_bytes());
        h[108..116].copy_from_slice(b"0001750\0");
        h[116..124].copy_from_slice(b"0001750\0");
        h[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
        h[136..148].copy_from_slice(b"15000000000\0");
        h[156] = flag;
        h[157..157 + link.len()].copy_from_slice(link.as_bytes());
        h[257..263].copy_from_slice(b"ustar\0");
        h[263..265].copy_from_slice(b"00");
        h[148..156].copy_from_slice(b"        ");
        let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
        h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        out.extend_from_slice(&h);
        out.extend_from_slice(data);
        out.resize(out.len() + pad(data.len() as u64) as usize, 0);
    }

    fn file(out: &mut Vec<u8>, name: &str, data: &[u8]) {
        entry(out, name, b'0', data, "", 0o644);
    }

    /// A GNU long name, then its entry.
    fn long_file(out: &mut Vec<u8>, name: &str, data: &[u8]) {
        let mut n = name.as_bytes().to_vec();
        n.push(0);
        entry(out, "././@LongLink", b'L', &n, "", 0o644);
        entry(out, &name[..90], b'0', data, "", 0o644);
    }

    fn end(out: &mut Vec<u8>) -> Vec<u8> {
        out.extend_from_slice(&[0u8; 1024]);
        std::mem::take(out)
    }

    fn gz(tar: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(tar).unwrap();
        e.finish().unwrap()
    }

    fn top(arch: &str) -> String {
        format!("bageo-call-{NEW}-linux-{arch}")
    }

    /// The release's archive for `arch`: Bageo, start.sh, assets, docs, a
    /// `.env` and `platform-tools` of its own (never taken), and a long name.
    fn release_tar(arch: &str) -> Vec<u8> {
        release_tar_of(arch, &elf(arch, "new agent"))
    }

    /// [release_tar] with `agent` as Bageo.
    fn release_tar_of(arch: &str, agent: &[u8]) -> Vec<u8> {
        let t = top(arch);
        let mut b = Vec::new();
        entry(&mut b, &format!("{t}/"), b'5', b"", "", 0o755);
        entry(&mut b, &format!("{t}/agent"), b'0', agent, "", 0o755);
        entry(&mut b, &format!("{t}/start.sh"), b'0', b"#!/bin/sh\necho new\n", "", 0o755);
        entry(&mut b, &format!("{t}/assets/"), b'5', b"", "", 0o755);
        file(&mut b, &format!("{t}/assets/hold.wav"), b"new hold");
        file(&mut b, &format!("{t}/assets/voices/en.wav"), b"new voice");
        file(&mut b, &format!("{t}/docs/en/README.md"), b"new docs");
        file(&mut b, &format!("{t}/.env"), b"GEMINI_API_KEY=from-the-release");
        file(&mut b, &format!("{t}/platform-tools/adb"), b"release adb");
        long_file(&mut b, &format!("{t}/docs/en/{}.md", "a-long-name-".repeat(8)), b"long");
        end(&mut b)
    }

    fn sums(x64: &[u8], arm64: Option<&[u8]>) -> Vec<u8> {
        let mut s = format!("{}  bageo-call-{NEW}-windows-x64-setup.exe\n{}  {}\n", sha(b"exe"), sha(x64), tar_name(NEW, "x64"));
        if let Some(a) = arm64 {
            s.push_str(&format!("{}  {}\n", sha(a), tar_name(NEW, "arm64")));
        }
        s.into_bytes()
    }

    fn sign(k: &Key, body: &[u8], ver: &str) -> Vec<u8> {
        let st = signing::program_stamp(ver, now() - 60, 366).unwrap();
        signing::sign_program_file(&k.seed, SUMS_NAME, body, &st).unwrap().into_bytes()
    }

    /// Bageo's latest release: its list (`sums`) signed with `sig`; each archive once.
    fn release(sums: Vec<u8>, sig: Option<Vec<u8>>, archives: Vec<(String, Vec<u8>)>) -> Server {
        let archives = Mutex::new(archives);
        Server::start_raw(move |path| {
            if path == LATEST_SUMS {
                Reply::Redirect(format!("{TAG}{SUMS_NAME}"))
            } else if path == format!("{TAG}{SUMS_NAME}") {
                Reply::Body(sums.clone())
            } else if path == format!("{TAG}{SUMS_NAME}{SIG2_SUFFIX}") {
                sig.clone().map_or(Reply::NotFound, Reply::Body)
            } else if let Some(name) = path.strip_prefix(TAG) {
                let mut a = archives.lock().unwrap();
                match a.iter().position(|(n, _)| n == name) {
                    Some(i) => Reply::Body(a.remove(i).1),
                    None => Reply::NotFound,
                }
            } else {
                Reply::NotFound
            }
        })
    }

    /// Both archives, signed by `k`.
    fn good(k: &Key) -> Server {
        let (x64, arm) = (gz(&release_tar("x64")), gz(&release_tar("arm64")));
        let s = sums(&x64, Some(&arm));
        release(s.clone(), Some(sign(k, &s, NEW)), vec![(tar_name(NEW, "x64"), x64), (tar_name(NEW, "arm64"), arm)])
    }

    /// An unpacked archive as the owner uses it: Bageo, start.sh, assets with
    /// a sound of their own, `.env`, `platform-tools`, the data folder, a file
    /// of their own; the data folder elsewhere for the updates' notes.
    struct Setup {
        d: Dir,
        place: Place,
        install: PathBuf,
        trust: PathBuf,
    }

    fn setup() -> Setup {
        let d = tmp();
        let install = d.0.join("opt").join("bageo-call-2.7.4-linux-x64");
        for (p, body) in [
            ("agent", "old agent"),
            ("start.sh", "old start"),
            ("assets/hold.wav", "old hold"),
            ("assets/mine.wav", "my own sound"),
            ("docs/en/README.md", "old docs"),
            ("docs/en/gone.md", "old only"),
            (".env", "GEMINI_API_KEY=mine"),
            ("platform-tools/adb", "my adb"),
            ("data/calls/settings.json", "{}"),
            ("notes.txt", "mine"),
        ] {
            let path = install.join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        }
        let data_dir = install.join("data").join("calls");
        let place = Place { data_dir, app_dir: install.clone(), max_bytes: 1024 * 1024 };
        let trust = d.0.join(update_trust::FILE);
        Setup { d, place, install, trust }
    }

    fn src(s: &Server, k: &Key, trust: &Path) -> Source {
        Source::local_program(s.port).with_program_keys(vec![k.public]).with_trust(trust.to_path_buf())
    }

    fn here(arch: &'static str, install: &Path) -> Here {
        let restart = Restart {
            exe: install.join("agent"),
            arg0: install.join("agent").into_os_string(),
            args: vec!["--console".into()],
            env: vec![("PATH".into(), "/usr/bin:/bin".into())],
            cwd: install.to_path_buf(),
        };
        Here { password_set: true, arch, restart }
    }

    async fn press(h: &Here, src: &Source, place: &Place, busy: bool) -> (Answer, Option<Plan>) {
        run(h, src, place, now(), || std::future::ready(busy)).await
    }

    fn read(p: &Path) -> String {
        std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
    }

    /// Every file under `dir` with what it holds, `.bageo-update` and the
    /// updates' notes in the data folder left out.
    fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
        fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                let rel = p.strip_prefix(base).unwrap().to_string_lossy().into_owned();
                if rel == WORK_DIR || p == base.join("data").join("calls").join(UPDATES_DIR) {
                    continue;
                }
                if e.file_type().unwrap().is_dir() {
                    walk(base, &p, out);
                } else {
                    out.push((rel, std::fs::read(&p).unwrap()));
                }
            }
        }
        let mut out = Vec::new();
        walk(dir, dir, &mut out);
        out.sort();
        out
    }

    /// What a refused update leaves: nothing downloaded or unpacked, no
    /// `pending.json`, the program folder as it was.
    fn nothing_left(t: &Setup, before: &[(String, Vec<u8>)], what: &str) {
        let left: Vec<String> = std::fs::read_dir(t.place.updates()).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        assert!(left.is_empty(), "{what}: {left:?}");
        assert!(!t.install.join(WORK_DIR).join(NEW_DIR).exists(), "{what}: nothing unpacked stays");
        assert_eq!(tree(&t.install), before, "{what}: the program folder as it was");
    }

    #[test]
    fn this_processor_picks_its_archive() {
        assert_eq!((tar_arch("x86_64"), tar_arch("aarch64"), tar_arch("arm"), tar_arch("riscv64")), (Some("x64"), Some("arm64"), None, None));
        let (x64, arm) = (b"x".as_slice(), b"a".as_slice());
        let text = String::from_utf8(sums(x64, Some(arm))).unwrap();
        assert_eq!(tar_in_sums(&text, "x64"), Ok((NEW.into(), tar_name(NEW, "x64"), sha(x64))));
        assert_eq!(tar_in_sums(&text, "arm64"), Ok((NEW.into(), tar_name(NEW, "arm64"), sha(arm))));
        let only_x64 = String::from_utf8(sums(x64, None)).unwrap();
        assert!(tar_in_sums(&only_x64, "arm64").is_err(), "a release with no arm64 archive");
        for (what, text) in [
            ("two", format!("{text}{}  {}\n", sha(b"y"), tar_name("99.1.1", "x64"))),
            ("a candidate build", format!("{}  bageo-call-2.7.0-1a2b3c4-linux-x64.tar.gz\n", sha(b"y"))),
            ("a path", format!("{}  ../{}\n", sha(b"y"), tar_name("2.7.0", "x64"))),
            ("the Mac's image", format!("{}  bageo-call-2.7.0-macos-x64.dmg\n", sha(b"y"))),
        ] {
            assert!(tar_in_sums(&text, "x64").is_err(), "{what}");
        }
        assert_eq!(tar_version("bageo-call-10.0.1-linux-arm64.tar.gz", "arm64"), Some("10.0.1"));
        assert_eq!(tar_version("bageo-call-10.0.1-linux-arm64.tar.gz", "x64"), None);
    }

    /// The signed list at a check: the version when it names an archive for
    /// this processor, None when it names none; a bad signature is an error.
    #[tokio::test]
    async fn a_check_reads_whether_the_release_has_this_processors_archive() {
        let (k, other) = (key(), key());
        let t = setup();
        let s = good(&k);
        let client = pack_update::client_with(std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(listed(&client, &src(&s, &k, &t.trust), "arm64", now()).await, Ok(Some(NEW.into())));
        assert_eq!(s.asked(".tar.gz"), 0, "no archive downloaded at a check");
        assert_eq!(update_trust::load(&t.trust).unwrap().seen(PROGRAM), 0, "nothing remembered at a check");
        let x64 = gz(&release_tar("x64"));
        let only_x64 = sums(&x64, None);
        let s = release(only_x64.clone(), Some(sign(&k, &only_x64, NEW)), vec![]);
        assert_eq!(listed(&client, &src(&s, &k, &t.trust), "arm64", now()).await, Ok(None));
        assert_eq!(listed(&client, &src(&s, &k, &t.trust), "x64", now()).await, Ok(Some(NEW.into())));
        let s = release(only_x64.clone(), Some(sign(&other, &only_x64, NEW)), vec![]);
        assert!(listed(&client, &src(&s, &k, &t.trust), "x64", now()).await.is_err(), "another key");
        let s = release(only_x64, None, vec![]);
        assert!(listed(&client, &src(&s, &k, &t.trust), "x64", now()).await.is_err(), "no signature");
    }

    /// The signed archive for this processor is unpacked in the program
    /// folder and checked; `pending.json` names it; the plan keeps `.env`,
    /// `platform-tools` and the data folder; nothing is swapped yet.
    #[tokio::test]
    async fn this_processors_signed_archive_is_unpacked_beside_bageo() {
        for arch in ["x86_64", "aarch64"] {
            let name = tar_arch(arch).unwrap();
            let k = key();
            let s = good(&k);
            let t = setup();
            let before = tree(&t.install);
            let (a, plan) = press(&here(arch, &t.install), &src(&s, &k, &t.trust), &t.place, false).await;
            assert_eq!(a, Answer { outcome: Outcome::Started, version: Some(NEW.into()) }, "{arch}");
            assert_eq!(s.asked(&tar_name(NEW, name)), 1, "{arch}");
            assert_eq!(s.asked(".tar.gz"), 1, "{arch}: only this processor's archive");
            let plan = plan.unwrap();
            let stage = t.install.join(WORK_DIR).join(NEW_DIR);
            assert_eq!((plan.stage.as_path(), plan.install.as_path(), plan.version.as_str()), (stage.as_path(), t.install.as_path(), NEW));
            assert!(runs_here(&stage.join("agent"), name), "{arch}");
            assert_eq!(read(&stage.join("assets/voices/en.wav")), "new voice");
            assert_eq!(tree(&t.install), before, "{arch}: nothing swapped yet");
            let p = super::super::read_pending(&t.place.updates()).unwrap();
            assert_eq!((p.to.as_str(), p.file.as_str()), (NEW, tar_name(NEW, name).as_str()));
            let left: Vec<String> = std::fs::read_dir(t.place.updates()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            assert_eq!(left, [PENDING_FILE], "{arch}: the archive is gone once unpacked");
            for k in [".env", "platform-tools", "data", WORK_DIR] {
                assert!(plan.keep.contains(&OsString::from(k)), "{k}");
            }
            assert_eq!(update_trust::load(&t.trust).unwrap().seen(PROGRAM), signing::program_seq(NEW).unwrap());
        }
    }

    /// No signature, another key's, a list signed for another version, an
    /// archive that is not the signed one, a release with no archive for
    /// this processor: nothing is unpacked and nothing stays.
    #[tokio::test]
    async fn a_bad_signature_or_checksum_unpacks_nothing() {
        let (k, other) = (key(), key());
        let x64 = gz(&release_tar("x64"));
        let mut changed = x64.clone();
        let last = changed.len() - 1;
        changed[last] ^= 1;
        let s = sums(&x64, None);
        for (what, sig, archive, arch, want) in [
            ("no signature", None, x64.clone(), "x86_64", Outcome::Unsigned),
            ("another key", Some(sign(&other, &s, NEW)), x64.clone(), "x86_64", Outcome::Unsigned),
            ("signed for another version", Some(sign(&k, &s, "99.2.0")), x64.clone(), "x86_64", Outcome::Unsigned),
            ("not the signed archive", Some(sign(&k, &s, NEW)), changed.clone(), "x86_64", Outcome::Failed),
            ("no archive for arm64", Some(sign(&k, &s, NEW)), x64.clone(), "aarch64", Outcome::Failed),
        ] {
            let server = release(s.clone(), sig, vec![(tar_name(NEW, "x64"), archive)]);
            let t = setup();
            let before = tree(&t.install);
            let (a, plan) = press(&here(arch, &t.install), &src(&server, &k, &t.trust), &t.place, false).await;
            assert_eq!(a.outcome, want, "{what}");
            assert!(plan.is_none(), "{what}");
            nothing_left(&t, &before, what);
        }
    }

    /// No password, a call, a processor no release is built for, a program
    /// folder that cannot be written: nothing is asked, unpacked or kept.
    #[tokio::test]
    async fn no_password_a_call_another_processor_or_a_read_only_folder_is_refused() {
        let k = key();
        for (what, password, arch, busy, want) in [
            ("no password", false, "x86_64", false, Outcome::NoPassword),
            ("a call", true, "x86_64", true, Outcome::BusyCall),
            ("another processor", true, "riscv64", false, Outcome::Unsupported),
        ] {
            let s = good(&k);
            let t = setup();
            let before = tree(&t.install);
            let h = Here { password_set: password, ..here(arch, &t.install) };
            let (a, _) = press(&h, &src(&s, &k, &t.trust), &t.place, busy).await;
            assert_eq!(a.outcome, want, "{what}");
            assert!(s.hits.lock().unwrap().is_empty(), "{what}: nothing asked");
            nothing_left(&t, &before, what);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let t = setup();
            assert_eq!(offer_for(&t.install, "x86_64"), Offer::Yes);
            assert_eq!(offer_for(&t.install, "riscv64"), Offer::No);
            let before = tree(&t.install);
            std::fs::set_permissions(&t.install, std::fs::Permissions::from_mode(0o555)).unwrap();
            let offered = offer_for(&t.install, "x86_64");
            let s = good(&k);
            let (a, plan) = press(&here("x86_64", &t.install), &src(&s, &k, &t.trust), &t.place, false).await;
            std::fs::set_permissions(&t.install, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(offered, Offer::NotWritable, "no button, and why");
            assert_eq!((a.outcome, plan), (Outcome::NotWritable, None));
            assert!(s.hits.lock().unwrap().is_empty(), "nothing asked");
            nothing_left(&t, &before, "read-only folder");
            // A folder the new version writes into that cannot be written.
            let t = setup();
            let before = tree(&t.install);
            let assets = t.install.join("assets");
            std::fs::set_permissions(&assets, std::fs::Permissions::from_mode(0o555)).unwrap();
            let (a, _) = press(&here("x86_64", &t.install), &src(&good(&k), &k, &t.trust), &t.place, false).await;
            std::fs::set_permissions(&assets, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(a.outcome, Outcome::NotWritable);
            nothing_left(&t, &before, "read-only assets");
        }
    }

    fn unpack_bytes(tar: &[u8], lim: &Limits) -> (Dir, io::Result<BTreeMap<PathBuf, String>>) {
        let d = tmp();
        let into = d.0.join("new");
        std::fs::create_dir_all(&into).unwrap();
        let r = unpack_from(&mut io::Cursor::new(tar.to_vec()), &into, "top", lim);
        (d, r)
    }

    /// A path out of the archive's folder (`..`, a whole path, another
    /// folder), a link of either kind, a device, a name given twice, a file
    /// or the whole too large, too many entries, a broken header or a
    /// stream cut off: refused, and nothing is written outside.
    #[test]
    fn an_archive_that_leads_out_or_holds_links_is_refused() {
        let ok = |b: &mut Vec<u8>| {
            entry(b, "top/", b'5', b"", "", 0o755);
            file(b, "top/a.txt", b"a");
        };
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("..", {
                let mut b = Vec::new();
                ok(&mut b);
                file(&mut b, "top/../escaped.txt", b"x");
                end(&mut b)
            }),
            ("deep ..", {
                let mut b = Vec::new();
                file(&mut b, "top/a/../../../escaped.txt", b"x");
                end(&mut b)
            }),
            ("a whole path", {
                let mut b = Vec::new();
                file(&mut b, "/tmp/escaped.txt", b"x");
                end(&mut b)
            }),
            ("another folder", {
                let mut b = Vec::new();
                ok(&mut b);
                file(&mut b, "other/escaped.txt", b"x");
                end(&mut b)
            }),
            ("a symlink out", {
                let mut b = Vec::new();
                ok(&mut b);
                entry(&mut b, "top/link", b'2', b"", "../../escaped", 0o777);
                file(&mut b, "top/link/x", b"x");
                end(&mut b)
            }),
            ("a symlink inside", {
                let mut b = Vec::new();
                ok(&mut b);
                entry(&mut b, "top/link", b'2', b"", "a.txt", 0o777);
                end(&mut b)
            }),
            ("a hard link", {
                let mut b = Vec::new();
                ok(&mut b);
                entry(&mut b, "top/hard", b'1', b"", "/etc/passwd", 0o644);
                end(&mut b)
            }),
            ("a device", {
                let mut b = Vec::new();
                ok(&mut b);
                entry(&mut b, "top/dev", b'3', b"", "", 0o644);
                end(&mut b)
            }),
            ("a name given twice", {
                let mut b = Vec::new();
                ok(&mut b);
                file(&mut b, "top/a.txt", b"again");
                end(&mut b)
            }),
            ("a long name that leads out", {
                let mut b = Vec::new();
                ok(&mut b);
                let mut n = format!("top/{}../../escaped.txt", "x/".repeat(50)).into_bytes();
                n.push(0);
                entry(&mut b, "././@LongLink", b'L', &n, "", 0o644);
                file(&mut b, "top/harmless", b"x");
                end(&mut b)
            }),
            ("a pax path that leads out", {
                let mut b = Vec::new();
                ok(&mut b);
                let rec = "../escaped.txt";
                let body = format!("{} path={rec}\n", 6 + rec.len() + 1 + 2);
                entry(&mut b, "top/PaxHeader", b'x', body.as_bytes(), "", 0o644);
                file(&mut b, "top/harmless", b"x");
                end(&mut b)
            }),
            ("cut off", {
                let mut b = Vec::new();
                ok(&mut b);
                file(&mut b, "top/b.txt", &[7u8; 2000]);
                b.truncate(b.len() - 700);
                b
            }),
            ("no end", {
                let mut b = Vec::new();
                ok(&mut b);
                b
            }),
            ("a broken header", {
                let mut b = Vec::new();
                ok(&mut b);
                let at = b.len() - 1024;
                b[at] ^= 1;
                end(&mut b)
            }),
            ("nothing in it", {
                let mut b = Vec::new();
                entry(&mut b, "top/", b'5', b"", "", 0o755);
                end(&mut b)
            }),
        ];
        for (what, tar) in cases {
            let (d, r) = unpack_bytes(&tar, &LIMITS);
            assert!(r.is_err(), "{what}");
            assert!(!d.0.join("escaped.txt").exists() && !d.0.parent().unwrap().join("escaped.txt").exists(), "{what}: nothing outside");
            assert!(!d.0.join("new").join("link").join("x").exists(), "{what}");
        }
        let small = Limits { file: 10, total: 15, entries: 4 };
        for (what, files) in [("one file too large", vec![11usize]), ("all too large", vec![8, 8]), ("too many entries", vec![1, 1, 1, 1, 1])] {
            let mut b = Vec::new();
            for (i, n) in files.iter().enumerate() {
                file(&mut b, &format!("top/{i}"), &vec![1u8; *n]);
            }
            let (_d, r) = unpack_bytes(&end(&mut b), &small);
            assert!(r.is_err(), "{what}");
        }
        // The release's own archive unpacks whole, a long name included.
        let (_d, r) = unpack_bytes(&release_tar("x64"), &LIMITS);
        assert!(r.is_err(), "another top folder than asked");
        let d = tmp();
        let into = d.0.join("new");
        std::fs::create_dir_all(&into).unwrap();
        let files = unpack_from(&mut io::Cursor::new(release_tar("x64")), &into, &top("x64"), &LIMITS).unwrap();
        assert_eq!(files.get(Path::new("assets/hold.wav")), Some(&sha(b"new hold")), "each file with its SHA-256");
        assert_eq!(files.len(), 8);
        assert_eq!(read(&into.join("assets/hold.wav")), "new hold");
        assert_eq!(read(&into.join(format!("docs/en/{}.md", "a-long-name-".repeat(8)))), "long");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(into.join("agent")).unwrap().permissions().mode() & 0o777, 0o755);
            assert_eq!(std::fs::metadata(into.join("assets/hold.wav")).unwrap().permissions().mode() & 0o777, 0o644);
        }
    }

    /// An archive as the system's own `tar` writes it (GNU tar on Linux,
    /// bsdtar with pax headers on a Mac) unpacks the same; its link is refused.
    #[cfg(unix)]
    #[test]
    fn an_archive_from_the_systems_tar_unpacks() {
        let d = tmp();
        let src = d.0.join("src");
        let t = top("x64");
        let long = format!("{}.md", "a-much-longer-name-".repeat(7));
        for (p, body) in [("agent", "a"), ("start.sh", "s"), ("assets/hold.wav", "h"), (long.as_str(), "l")] {
            let path = src.join(&t).join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        }
        let archive = d.0.join("a.tar.gz");
        let made = std::process::Command::new("tar").env("COPYFILE_DISABLE", "1").arg("-C").arg(&src).arg("-czf").arg(&archive).arg(&t).status();
        let Ok(made) = made else { return };
        assert!(made.success());
        let into = d.0.join("new");
        std::fs::create_dir_all(&into).unwrap();
        unpack(&archive, &into, &t, &LIMITS).unwrap();
        assert_eq!((read(&into.join("assets/hold.wav")), read(&into.join(&long))), ("h".into(), "l".into()));
        std::os::unix::fs::symlink("/etc", src.join(&t).join("etc")).unwrap();
        let archive = d.0.join("b.tar.gz");
        assert!(std::process::Command::new("tar").env("COPYFILE_DISABLE", "1").arg("-C").arg(&src).arg("-czf").arg(&archive).arg(&t).status().unwrap().success());
        let into = d.0.join("new2");
        std::fs::create_dir_all(&into).unwrap();
        assert!(unpack(&archive, &into, &t, &LIMITS).is_err(), "a link");
        assert!(!into.join("etc").exists());
    }

    /// The version unpacked by a press, ready to swap.
    async fn staged(t: &Setup) -> Plan {
        let k = key();
        let s = good(&k);
        let (a, plan) = press(&here("x86_64", &t.install), &src(&s, &k, &t.trust), &t.place, false).await;
        assert_eq!(a.outcome, Outcome::Started);
        plan.unwrap()
    }

    /// The swap: each file of the new version in place, the old one kept in
    /// `old`; `.env`, `platform-tools`, the data folder and what the owner
    /// added (in the folder and in `assets`) stay as they were, even where
    /// the release has its own `.env`.
    #[tokio::test]
    async fn the_swap_keeps_env_platform_tools_data_and_the_owners_files() {
        let t = setup();
        let plan = staged(&t).await;
        let w = Work::of(&plan.install, &plan.stage);
        let steps = swap(&w, &plan.keep).unwrap();
        assert!(!steps.is_empty());
        assert!(runs_here(&t.install.join("agent"), "x64"), "the new Bageo");
        assert_eq!(read(&t.install.join("start.sh")), "#!/bin/sh\necho new\n");
        assert_eq!(read(&t.install.join("assets/hold.wav")), "new hold");
        assert_eq!(read(&t.install.join("assets/voices/en.wav")), "new voice");
        assert_eq!(read(&t.install.join("docs/en/README.md")), "new docs");
        for (p, mine) in [(".env", "GEMINI_API_KEY=mine"), ("platform-tools/adb", "my adb"), ("data/calls/settings.json", "{}"), ("notes.txt", "mine"), ("assets/mine.wav", "my own sound"), ("docs/en/gone.md", "old only")] {
            assert_eq!(read(&t.install.join(p)), mine, "{p}");
        }
        assert!(!t.install.join("platform-tools/release adb").exists());
        let old = t.install.join(WORK_DIR).join(OLD_DIR);
        assert_eq!((read(&old.join("agent")), read(&old.join("assets/hold.wav"))), ("old agent".into(), "old hold".into()));
        assert!(!old.join(".env").exists() && !old.join("assets/mine.wav").exists(), "what was not replaced is not kept twice");
        assert!(!w.journal.exists() && !w.stage.exists(), "the swap's note and the unpacked copy are gone");
        // The new one cannot start: everything goes back.
        roll_back(&w, &steps).unwrap();
        assert_eq!(read(&t.install.join("agent")), "old agent");
        assert_eq!(read(&t.install.join("assets/hold.wav")), "old hold");
        assert!(!t.install.join("assets/voices").exists(), "what the new version brought goes");
        assert_eq!(read(&t.install.join(".env")), "GEMINI_API_KEY=mine");
    }

    /// A step that fails halfway (a folder that cannot be written): every
    /// step made goes back, the program folder is as it was. A swap stopped
    /// halfway (the computer went off) is put back at the next start.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_swap_that_fails_or_stops_halfway_puts_everything_back() {
        use std::os::unix::fs::PermissionsExt;
        let t = setup();
        let before = tree(&t.install);
        let plan = staged(&t).await;
        let w = Work::of(&plan.install, &plan.stage);
        // `docs/en` comes after `agent` and `assets`: those are swapped first.
        let docs = t.install.join("docs").join("en");
        std::fs::set_permissions(&docs, std::fs::Permissions::from_mode(0o555)).unwrap();
        let r = swap(&w, &plan.keep);
        std::fs::set_permissions(&docs, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(r.is_err());
        assert_eq!(tree(&t.install), before, "as it was");
        assert!(!w.journal.exists() && !w.stage.exists());
        // Stopped after a few steps, the journal left: the next start puts it back.
        for n in [1, 2, 5, 9] {
            let t = setup();
            let before = tree(&t.install);
            let plan = staged(&t).await;
            let w = Work::of(&plan.install, &plan.stage);
            assert!(swap_steps(&w, &plan.keep, Some(n), &mut Vec::new()).is_err());
            // One step: `agent` only has a second name in `old` yet.
            assert_eq!(tree(&t.install) != before, n > 1, "{n}: halfway");
            clear_at_start(&t.place.data_dir, &t.install, now());
            assert_eq!(tree(&t.install), before, "{n}: put back at start");
            assert!(!w.journal.exists() && !w.stage.exists(), "{n}");
            assert!(!t.place.updates().join(PENDING_FILE).exists(), "{n}");
        }
        // A journal of a process still running (another Bageo swapping) is left alone.
        let t = setup();
        let plan = staged(&t).await;
        let w = Work::of(&plan.install, &plan.stage);
        assert!(swap_steps(&w, &plan.keep, Some(3), &mut Vec::new()).is_err());
        let mut other = std::process::Command::new("/bin/sleep").arg("5").spawn().unwrap();
        owned_by(&w.journal, &Owner::of(other.id()));
        clear_at_start(&t.place.data_dir, &t.install, now());
        let _ = other.kill();
        let _ = other.wait();
        assert!(w.journal.exists() && w.stage.exists(), "left for the Bageo that swaps");
    }

    /// The journal at `path` names `o` as the process that swaps.
    #[cfg(unix)]
    fn owned_by(path: &Path, o: &Owner) {
        let text = read(path);
        let (_, steps) = text.split_once('\n').unwrap();
        std::fs::write(path, format!("{}\n{steps}", o.line())).unwrap();
    }

    /// At start-up with no swap noted: the unpacked copy goes (unless an
    /// update was started a moment ago); the version kept from before stays.
    #[tokio::test]
    async fn start_up_clears_what_an_unfinished_update_left() {
        let t = setup();
        let plan = staged(&t).await;
        let old = t.install.join(WORK_DIR).join(OLD_DIR);
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("agent"), "kept").unwrap();
        clear_at_start(&t.place.data_dir, &t.install, now());
        assert!(plan.stage.exists(), "an update started a moment ago");
        clear_at_start(&t.place.data_dir, &t.install, now() + super::super::PENDING_FRESH_SECS + 1);
        assert!(!plan.stage.exists());
        assert_eq!(read(&old.join("agent")), "kept");
        // A program folder with no update in it: nothing happens.
        let t = setup();
        let before = tree(&t.install);
        clear_at_start(&t.place.data_dir, &t.install, now());
        assert_eq!(tree(&t.install), before);
    }

    /// Bageo starts again as it was started: its path, its `argv[0]`, its
    /// arguments, only its own environment and its working folder.
    #[cfg(unix)]
    #[test]
    fn bageo_starts_again_as_it_was_started() {
        let d = tmp();
        let exe = d.0.join("agent");
        let out = d.0.join("out");
        script(&exe, &format!("{{ echo \"$0\"; echo \"$@\"; echo \"$BAGEO_T\"; echo \"${{HOME:-none}}\"; pwd; }} > '{}'", out.display()));
        let cwd = d.0.join("wd");
        std::fs::create_dir_all(&cwd).unwrap();
        let r = Restart {
            exe: exe.clone(),
            arg0: "./agent".into(),
            args: vec!["--console".into(), "--no-browser".into()],
            env: vec![("BAGEO_T".into(), "kept".into()), ("PATH".into(), "/usr/bin:/bin".into())],
            cwd: cwd.clone(),
        };
        let cmd = r.command();
        assert_eq!(cmd.get_program(), exe.as_os_str());
        assert!(spawn_retrying(&mut r.command()).unwrap().wait().unwrap().success());
        let got = read(&out);
        let lines: Vec<&str> = got.lines().collect();
        assert_eq!(lines[1..4], ["--console --no-browser", "kept", "none"], "only its own environment (no HOME of this process)");
        assert_eq!(std::fs::canonicalize(lines[4]).unwrap(), std::fs::canonicalize(&cwd).unwrap());
        let dbg = format!("{r:?}");
        assert!(!dbg.contains("kept"), "no environment value in the log: {dbg}");
        let this = Restart::of_this(exe);
        assert_eq!(this.args, std::env::args_os().skip(1).collect::<Vec<_>>());
    }

    /// A shell script at `path`, written whole and closed before it is run.
    #[cfg(unix)]
    fn script(path: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        let mut f = std::fs::File::create(path).unwrap();
        f.write_all(format!("#!/bin/sh\n{body}\n").as_bytes()).unwrap();
        f.sync_all().unwrap();
        drop(f);
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    fn mode_of(p: &Path) -> u32 {
        use std::os::unix::fs::MetadataExt;
        std::fs::symlink_metadata(p).unwrap().mode() & 0o777
    }

    /// [elf] that names `interp` as its loader (`PT_INTERP`).
    #[cfg(unix)]
    fn elf_loader(arch: &str, interp: &str) -> Vec<u8> {
        let mut b = elf(arch, "");
        b.truncate(64);
        b[32..40].copy_from_slice(&64u64.to_le_bytes());
        b[54..56].copy_from_slice(&56u16.to_le_bytes());
        b[56..58].copy_from_slice(&1u16.to_le_bytes());
        let mut ph = [0u8; 56];
        ph[0..4].copy_from_slice(&3u32.to_le_bytes());
        ph[8..16].copy_from_slice(&120u64.to_le_bytes());
        ph[32..40].copy_from_slice(&(interp.len() as u64 + 1).to_le_bytes());
        b.extend_from_slice(&ph);
        b.extend_from_slice(interp.as_bytes());
        b.push(0);
        b
    }

    /// The x64 archive `tar`, signed by `k`.
    #[cfg(unix)]
    fn serve_x64(k: &Key, tar: &[u8]) -> Server {
        let x64 = gz(tar);
        let s = sums(&x64, None);
        release(s.clone(), Some(sign(k, &s, NEW)), vec![(tar_name(NEW, "x64"), x64)])
    }

    /// A (the old one): `.bageo-update` a link to another folder, or a folder
    /// others can write into with a link planted in it: nothing is written
    /// through the link; the folder is made anew, 0700, this user's.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_work_folder_is_bageos_own_never_a_link() {
        use std::os::unix::fs::PermissionsExt;
        let t = setup();
        let outside = t.d.0.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, t.install.join(WORK_DIR)).unwrap();
        let plan = staged(&t).await;
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing through the link");
        assert!(std::fs::symlink_metadata(t.install.join(WORK_DIR)).unwrap().is_dir());
        assert_eq!((mode_of(&t.install.join(WORK_DIR)), mode_of(&plan.stage)), (0o700, 0o700));
        assert!(runs_here(&plan.stage.join("agent"), "x64"));
        // Others could write into it: what is in it goes.
        let t = setup();
        let work = t.install.join(WORK_DIR);
        std::fs::create_dir_all(work.join(OLD_DIR)).unwrap();
        std::fs::write(work.join(OLD_DIR).join("agent"), "planted").unwrap();
        std::os::unix::fs::symlink(&outside, work.join(NEW_DIR)).unwrap();
        std::fs::set_permissions(&work, std::fs::Permissions::from_mode(0o777)).unwrap();
        let plan = staged(&t).await;
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing through the planted link");
        assert_eq!(mode_of(&work), 0o700);
        assert!(!work.join(OLD_DIR).exists(), "nothing others could have put there stays");
        assert!(std::fs::symlink_metadata(&plan.stage).unwrap().is_dir());
        // Bageo's own folder (0755): made 0700, what it kept stays.
        let t = setup();
        let work = t.install.join(WORK_DIR);
        std::fs::create_dir_all(work.join(OLD_DIR)).unwrap();
        std::fs::write(work.join(OLD_DIR).join("agent"), "kept").unwrap();
        std::fs::set_permissions(&work, std::fs::Permissions::from_mode(0o755)).unwrap();
        let _ = staged(&t).await;
        assert_eq!(mode_of(&work), 0o700);
        assert_eq!(read(&work.join(OLD_DIR).join("agent")), "kept");
        // At start-up, a link in its place is left alone: nothing through it.
        let t = setup();
        let inside = outside.join(NEW_DIR);
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::write(inside.join("x"), "x").unwrap();
        std::os::unix::fs::symlink(&outside, t.install.join(WORK_DIR)).unwrap();
        clear_at_start(&t.place.data_dir, &t.install, now() + super::super::PENDING_FRESH_SECS + 1);
        assert_eq!(read(&inside.join("x")), "x");
    }

    /// A (the new version changed between its unpacking and the swap): a
    /// file changed, added, gone, a link in its place or a second name for
    /// it: nothing is replaced, the update is given up and says why (F).
    #[cfg(unix)]
    #[tokio::test]
    async fn a_new_version_changed_after_it_was_unpacked_is_not_put_in_place() {
        type Tamper = fn(&Path, &Path);
        let cases: [(&str, Tamper); 5] = [
            ("changed", |stage, _| std::fs::write(stage.join("start.sh"), "#!/bin/sh\necho other\n").unwrap()),
            ("added", |stage, _| std::fs::write(stage.join("assets").join("extra.wav"), "x").unwrap()),
            ("gone", |stage, _| std::fs::remove_file(stage.join("docs/en/README.md")).unwrap()),
            ("a link", |stage, out| {
                std::fs::write(out.join("elsewhere"), "#!/bin/sh\necho new\n").unwrap();
                std::fs::remove_file(stage.join("start.sh")).unwrap();
                std::os::unix::fs::symlink(out.join("elsewhere"), stage.join("start.sh")).unwrap();
            }),
            ("a second name", |stage, out| std::fs::hard_link(stage.join("start.sh"), out.join("second")).unwrap()),
        ];
        for (what, tamper) in cases {
            let t = setup();
            let before = tree(&t.install);
            let plan = staged(&t).await;
            tamper(&plan.stage, &t.d.0);
            assert_eq!(put_in_place(&plan).map(|_| ()), Err(Outcome::Failed), "{what}");
            assert_eq!(tree(&t.install), before, "{what}: nothing replaced");
            assert!(!plan.stage.exists() && !t.install.join(WORK_DIR).join(JOURNAL).exists(), "{what}");
            assert!(!t.place.updates().join(PENDING_FILE).exists(), "{what}");
            assert_eq!(super::super::program_ended(&t.place.data_dir), Some((NEW.to_string(), "failed".to_string())), "{what}: the page says so");
        }
        // As it was unpacked: in place, and nothing says it ended.
        let t = setup();
        let plan = staged(&t).await;
        assert_eq!(super::super::program_ended(&t.place.data_dir), None, "under way");
        assert!(!put_in_place(&plan).unwrap().is_empty());
        assert!(runs_here(&t.install.join("agent"), "x64"));
        assert_eq!(ended(&t.place.updates()), None);
    }

    /// B: a journal with a path that is not plain (a whole path, `..`, `.`,
    /// empty), through a link, or too large: nothing is put back from it,
    /// nothing outside is touched, and it stays.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_journal_that_does_not_read_puts_nothing_back() {
        let lines = |victim: &Path| {
            [
                format!("keep\t{}", victim.display()),
                "put\t../outside".to_string(),
                "keep\tassets/../../outside".to_string(),
                "keep\t.".to_string(),
                "put\t".to_string(),
                "keep\tassets/./hold.wav".to_string(),
                "keep".to_string(),
            ]
        };
        for n in 0..lines(Path::new("/x")).len() + 2 {
            let t = setup();
            let victim = t.d.0.join("victim");
            std::fs::write(&victim, "mine").unwrap();
            let plan = staged(&t).await;
            let w = Work::of(&plan.install, &plan.stage);
            assert!(swap_steps(&w, &plan.keep, Some(5), &mut Vec::new()).is_err());
            assert_eq!((mode_of(&w.journal), mode_of(&t.install.join(WORK_DIR))), (0o600, 0o700), "only this user");
            let halfway = tree(&t.install);
            let what = if let Some(l) = lines(&victim).get(n) {
                let text = read(&w.journal);
                std::fs::write(&w.journal, format!("{text}{l}\nput\tagent\n")).unwrap();
                l.clone()
            } else if n == lines(&victim).len() {
                let real = t.d.0.join("journal");
                std::fs::rename(&w.journal, &real).unwrap();
                std::os::unix::fs::symlink(&real, &w.journal).unwrap();
                "a link".to_string()
            } else {
                let text = read(&w.journal);
                std::fs::write(&w.journal, format!("{text}{}", "keep\tdocs\n".repeat((MAX_JOURNAL_BYTES / 10 + 1) as usize))).unwrap();
                "too large".to_string()
            };
            assert!(read_journal(&w.journal).is_err(), "{what}");
            clear_at_start(&t.place.data_dir, &t.install, now());
            assert_eq!(read(&victim), "mine", "{what}");
            assert!(!t.d.0.join("outside").exists(), "{what}");
            assert_eq!(tree(&t.install), halfway, "{what}: nothing put back");
            assert!(std::fs::symlink_metadata(&w.journal).is_ok(), "{what}: left as it is");
        }
    }

    /// B: putting back never goes through a link put in place of a folder
    /// of the program folder.
    #[cfg(unix)]
    #[tokio::test]
    async fn putting_back_never_goes_through_a_link() {
        let t = setup();
        let plan = staged(&t).await;
        let w = Work::of(&plan.install, &plan.stage);
        std::fs::create_dir_all(w.old.join("assets")).unwrap();
        std::fs::write(w.old.join("assets").join("hold.wav"), "kept").unwrap();
        let outside = t.d.0.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("mine.wav"), "mine").unwrap();
        std::fs::remove_dir_all(t.install.join("assets")).unwrap();
        std::os::unix::fs::symlink(&outside, t.install.join("assets")).unwrap();
        let steps = [Step::Put(PathBuf::from("assets/mine.wav")), Step::Keep(PathBuf::from("assets/hold.wav"))];
        assert!(roll_back(&w, &steps).is_err());
        assert!(!outside.join("hold.wav").exists(), "nothing put through the link");
        assert_eq!(read(&outside.join("mine.wav")), "mine", "nothing removed through the link");
        assert_eq!(read(&w.old.join("assets").join("hold.wav")), "kept");
    }

    /// C: the swapping process is told by its number, this boot and its
    /// start; the system's first process or one of another user is not it.
    #[cfg(unix)]
    #[test]
    fn only_the_bageo_that_swaps_is_alive() {
        assert!(!alive(&Owner { pid: 0, boot: String::new(), start: 0 }));
        assert!(!alive(&Owner::of(1)), "the system's first process (another user's: EPERM)");
        assert!(alive(&Owner::this()));
        let mut child = std::process::Command::new("/bin/sleep").arg("5").spawn().unwrap();
        let o = Owner::of(child.id());
        assert_eq!(Owner::parse(&o.line()), Some(o.clone()));
        assert_eq!(Owner::parse(&format!("pid\t{}", o.pid)), None, "a note without its boot and start");
        assert!(alive(&o));
        #[cfg(target_os = "linux")]
        {
            assert!(o.start > 0 && !o.boot.is_empty());
            assert!(!alive(&Owner { start: o.start + 1, ..o.clone() }), "another process given the same number");
            assert!(!alive(&Owner { boot: "another-boot".into(), ..o.clone() }), "before the computer started again");
        }
        let _ = child.kill();
        let _ = child.wait();
        assert!(!alive(&o));
    }

    /// C: a journal of a process given the same number later (Linux), or of
    /// the system's first process: its swap is put back at start-up.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_journal_of_a_process_that_is_not_the_swapping_one_is_put_back() {
        let mut child = std::process::Command::new("/bin/sleep").arg("5").spawn().unwrap();
        let o = Owner::of(child.id());
        let mut owners = vec![Owner::of(1)];
        if cfg!(target_os = "linux") {
            owners.push(Owner { start: o.start + 1, ..o.clone() });
        }
        for owner in owners {
            let t = setup();
            let before = tree(&t.install);
            let plan = staged(&t).await;
            let w = Work::of(&plan.install, &plan.stage);
            assert!(swap_steps(&w, &plan.keep, Some(5), &mut Vec::new()).is_err());
            owned_by(&w.journal, &owner);
            clear_at_start(&t.place.data_dir, &t.install, now());
            assert_eq!(tree(&t.install), before, "{owner:?}: put back");
            assert!(!w.journal.exists(), "{owner:?}");
            assert_eq!(ended(&t.place.updates()), Some((NEW.to_string(), "failed".to_string())));
        }
        let _ = child.kill();
        let _ = child.wait();
    }

    /// C: while a swap is noted and not put back, no update starts: nothing
    /// is downloaded and the version kept from before and its note stay.
    #[cfg(unix)]
    #[tokio::test]
    async fn no_update_starts_over_a_swap_not_put_back() {
        let t = setup();
        let plan = staged(&t).await;
        let w = Work::of(&plan.install, &plan.stage);
        assert!(swap_steps(&w, &plan.keep, Some(5), &mut Vec::new()).is_err());
        std::fs::remove_file(t.place.updates().join(PENDING_FILE)).unwrap();
        let (journal, old) = (read(&w.journal), tree(&w.old));
        let k = key();
        let s = good(&k);
        let (a, again) = press(&here("x86_64", &t.install), &src(&s, &k, &t.trust), &t.place, false).await;
        assert_eq!((a.outcome, again), (Outcome::Failed, None));
        assert!(s.hits.lock().unwrap().is_empty(), "nothing asked");
        assert_eq!((read(&w.journal), tree(&w.old)), (journal, old));
    }

    /// D: the system's loader is asked (`--list`) whether the new Bageo can
    /// start here: a library missing, a C library too old, a loader that
    /// fails or is not there stop it; a program that names none needs none.
    #[cfg(unix)]
    #[test]
    fn the_loader_says_whether_the_new_bageo_can_start_here() {
        let d = tmp();
        let asked = d.0.join("asked");
        let ld = |name: &str, body: &str| {
            let p = d.0.join(name);
            script(&p, body);
            p
        };
        let ok = ld("ld-ok", &format!("echo \"$@\" > '{}'\necho '  libc.so.6 => /lib/libc.so.6 (0x00007f00)'", asked.display()));
        let missing = ld("ld-missing", "echo '  libbageo.so.9 => not found'\necho '  libc.so.6 => /lib/libc.so.6 (0x00007f00)'");
        let old_libc = ld("ld-old", "echo 'agent: /lib/libc.so.6: version GLIBC_2.99 not found (required by agent)' >&2\nexit 1");
        let fails = ld("ld-fails", "echo 'cannot load' >&2\nexit 127");
        let agent = |name: &str, interp: &str| {
            let p = d.0.join(name);
            std::fs::write(&p, elf_loader("x64", interp)).unwrap();
            p
        };
        let a = agent("a-ok", ok.to_str().unwrap());
        assert_eq!(loads(&a), Ok(()));
        assert_eq!(read(&asked).trim(), format!("--list {}", a.display()), "only listed, nothing of Bageo run");
        assert!(loads(&agent("a-missing", missing.to_str().unwrap())).unwrap_err().contains("libbageo.so.9 => not found"));
        assert!(loads(&agent("a-old", old_libc.to_str().unwrap())).unwrap_err().contains("GLIBC_2.99"));
        assert!(loads(&agent("a-fails", fails.to_str().unwrap())).unwrap_err().contains("cannot load"));
        assert!(loads(&agent("a-none", "/nonexistent/ld-linux.so.2")).unwrap_err().contains("does not have"));
        assert!(loads(&agent("a-relative", "ld-linux.so.2")).is_err());
        let fixed = d.0.join("a-static");
        std::fs::write(&fixed, elf("x64", "static")).unwrap();
        assert_eq!(loads(&fixed), Ok(()), "no loader to ask");
        #[cfg(target_os = "linux")]
        assert_eq!(loads(&std::env::current_exe().unwrap()), Ok(()), "this test program, with the system's loader");
    }

    /// D: a new Bageo whose libraries this computer lacks: the press fails,
    /// nothing is unpacked or kept, nothing replaced.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_new_bageo_that_cannot_start_here_is_not_taken() {
        let d = tmp();
        let ld = d.0.join("ld-missing");
        script(&ld, "echo '  libbageo.so.9 => not found'");
        let k = key();
        let s = serve_x64(&k, &release_tar_of("x64", &elf_loader("x64", ld.to_str().unwrap())));
        let t = setup();
        let before = tree(&t.install);
        let (a, plan) = press(&here("x86_64", &t.install), &src(&s, &k, &t.trust), &t.place, false).await;
        assert_eq!((a.outcome, plan), (Outcome::Failed, None));
        nothing_left(&t, &before, "a library missing");
    }

    /// E: the journal is on the disk with who swaps before the first step,
    /// and each step's line before the step is made.
    #[tokio::test]
    async fn every_step_is_on_the_disk_before_it_is_made() {
        let t = setup();
        let plan = staged(&t).await;
        let w = Work::of(&plan.install, &plan.stage);
        SYNCS.with(|s| s.set(0));
        let mut steps = Vec::new();
        assert!(swap_steps(&w, &plan.keep, Some(4), &mut steps).is_err());
        assert_eq!(steps.len(), 4);
        assert_eq!(SYNCS.with(std::cell::Cell::get), 1 + 4, "who swaps, then each step");
    }

    /// F: a call that keeps Bageo as it was to close ends the update, and
    /// the page is told why.
    #[tokio::test]
    async fn a_call_that_keeps_bageo_says_why_the_update_ended() {
        let t = setup();
        let plan = staged(&t).await;
        let stays = !super::super::leave_with(&super::super::Closing::new(), Some(super::super::Leave::Linux(plan.clone())), None, true);
        assert!(stays);
        assert!(!plan.stage.exists() && !t.place.updates().join(PENDING_FILE).exists());
        assert_eq!(super::super::program_ended(&t.place.data_dir), Some((NEW.to_string(), "busy_call".to_string())));
        // The next press starts over: what the last one left is not said again.
        let k = key();
        let (a, _) = press(&here("x86_64", &t.install), &src(&good(&k), &k, &t.trust), &t.place, false).await;
        assert_eq!(a.outcome, Outcome::Started);
        assert_eq!(ended(&t.place.updates()), None);
    }

    /// G: a program file another thread held open for writing a moment ago
    /// (Linux: ETXTBSY) starts once it is free.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_program_file_busy_a_moment_starts_once_free() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp();
        let exe = d.0.join("busy");
        let f = std::fs::File::create(&exe).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        (&f).write_all(b"#!/bin/sh\nexit 0\n").unwrap();
        match std::process::Command::new(&exe).spawn() {
            // A kernel that lets a file open for writing run: nothing to wait for.
            Ok(mut c) => {
                let _ = c.wait();
                return;
            }
            Err(e) => assert!(text_busy(&e), "{e}"),
        }
        let held = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(f);
        });
        assert!(spawn_retrying(&mut std::process::Command::new(&exe)).unwrap().wait().unwrap().success());
        held.join().unwrap();
    }
}
