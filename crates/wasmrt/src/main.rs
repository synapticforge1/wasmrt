//! `wasmrt` — the command-line interface.
//!
//! Grows across the roadmap (`cmem/archive/roadmap-to-2.0.2.md`). Today it summarizes + type-checks a module,
//! calls an export, runs a WASI preview-1 program, assembles `.wat`, and runs `.wast` scripts.

// The CLI carries no `unsafe` either; `forbid` keeps it that way (`cmem/design-decisions.md`).
#![forbid(unsafe_code)]

use std::process::ExitCode;

// 🔒 Contract v47, §2.3: OUTPUT THAT COULD NOT BE WRITTEN IS A FAILURE. Every `print!` / `println!` in this file
// is these two, not std's: std's PANIC on a write error (exit 101 with `panic = "abort"`), and a closed stdout is a
// silent success to std on every platform. They go through [`out`], which records the first failure, and `main`
// turns it into exit 1 with the reason on stderr.
macro_rules! print {
    ($($t:tt)*) => { $crate::out::print(format_args!($($t)*)) };
}
macro_rules! println {
    () => { $crate::out::print(format_args!("\n")) };
    ($($t:tt)*) => { $crate::out::print(format_args!("{}\n", format_args!($($t)*))) };
}

/// The CLI's stdout and stderr, and the one record of a write to them that failed (contract v47, §2.3).
///
/// Three failures, each a run that "succeeded" before: the stream was CLOSED when the process started (`>&-`;
/// std writes into nothing and says it worked), the reader of a pipe is GONE (`| head -1`), or the write itself
/// failed (a full disk). The CLI's own output and a WASI guest's fd 1 / fd 2 ([`out::Stream`], handed to the guest's
/// context) all pass through here, so either side's failure fails the run.
mod out {
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

    static CLOSED: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
    /// 0: none. Else `fd << 4 | why`, why = 1 closed, 2 pipe reader gone, 3 another error. The FIRST is kept.
    static FAILED: AtomicU8 = AtomicU8::new(0);

    fn record(fd: u8, why: u8) {
        let _ = FAILED.compare_exchange(0, fd << 4 | why, Ordering::Relaxed, Ordering::Relaxed);
    }

    fn record_err(fd: u8, e: &std::io::Error) {
        record(fd, if e.kind() == std::io::ErrorKind::BrokenPipe { 2 } else { 3 });
    }

    /// Note which of stdout and stderr the process was started without. Called first in `main`.
    pub fn init() {
        let closed = closed_at_start();
        for (flag, c) in CLOSED.iter().zip(closed) {
            flag.store(c, Ordering::Relaxed);
        }
    }

    #[cfg(windows)]
    fn closed_at_start() -> [bool; 2] {
        use std::os::windows::io::AsRawHandle;
        // A process started without the stream has no handle: null, or INVALID_HANDLE_VALUE.
        let gone = |h: std::os::windows::io::RawHandle| h.is_null() || h as isize == -1;
        [gone(std::io::stdout().as_raw_handle()), gone(std::io::stderr().as_raw_handle())]
    }

    /// On unix a closed stream cannot be seen from `main`: before it, std's start-up (`sanitize_standard_fds`)
    /// reopens a closed fd 0, 1 or 2 onto `/dev/null`, READ-WRITE (2026-12-17, the 5.1.0 review's linux run:
    /// `>&-` exited 0). Safe Rust cannot run before that, so on Linux the stand-in is recognized after it, from
    /// `/proc`: an fd that is `/dev/null` opened read-write. A shell's `>/dev/null` opens it write-only, so it
    /// stays a success. `daemon(3)` and start-stop-daemon put a read-write `/dev/null` on all three, so a run
    /// whose fds 0, 1 and 2 are all one is taken as started that way, not closed (a run started with all three
    /// closed reads the same, and is not caught). Misread: a deliberate `1<>/dev/null` counts as closed. Without
    /// `/proc`, nothing counts as closed: a run never fails for want of it.
    #[cfg(target_os = "linux")]
    fn closed_at_start() -> [bool; 2] {
        let stand_in = |fd: u8| -> Option<bool> {
            let target = std::fs::read_link(format!("/proc/self/fd/{fd}")).ok()?;
            if target != std::path::Path::new("/dev/null") {
                return Some(false);
            }
            let info = std::fs::read_to_string(format!("/proc/self/fdinfo/{fd}")).ok()?;
            let flags = info.lines().find_map(|l| l.strip_prefix("flags:"))?.trim();
            Some(u32::from_str_radix(flags, 8).ok()? & 0o3 == 0o2) // the access mode is O_RDWR
        };
        let [i, o, e] = [0, 1, 2].map(|fd| stand_in(fd).unwrap_or(false));
        if i && o && e { [false, false] } else { [o, e] }
    }

    /// Other unix: std's stand-in is not told apart (no `/proc`), so a closed stream reads as `/dev/null`.
    #[cfg(not(any(windows, target_os = "linux")))]
    fn closed_at_start() -> [bool; 2] {
        [false, false]
    }

    /// fd 1 or fd 2 of the process, failing where std would pretend.
    pub struct Stream(pub u8);

    impl Write for Stream {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let fd = self.0;
            if CLOSED[usize::from(fd == 2)].load(Ordering::Relaxed) {
                record(fd, 1);
                return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "the stream is closed"));
            }
            let r = if fd == 2 { std::io::stderr().write(buf) } else { std::io::stdout().write(buf) };
            if let Err(e) = &r {
                record_err(fd, e);
            }
            r
        }
        fn flush(&mut self) -> std::io::Result<()> {
            let fd = self.0;
            if CLOSED[usize::from(fd == 2)].load(Ordering::Relaxed) {
                return Ok(());
            }
            let r = if fd == 2 { std::io::stderr().flush() } else { std::io::stdout().flush() };
            if let Err(e) = &r {
                record_err(fd, e);
            }
            r
        }
    }

    /// `print!`'s body: a failed write is recorded, never a panic.
    pub fn print(args: std::fmt::Arguments<'_>) {
        let _ = Stream(1).write_fmt(args);
    }

    /// The run's status, once its output is flushed: a recorded failure makes a success exit 1, and is named
    /// on stderr. A run that already failed keeps its own status (a trap's 1, a guest's `proc_exit(n)`).
    pub fn finish(code: std::process::ExitCode) -> std::process::ExitCode {
        let _ = Stream(1).flush();
        let f = FAILED.load(Ordering::Relaxed);
        if f == 0 {
            return code;
        }
        let stream = if f >> 4 == 2 { "stderr" } else { "stdout" };
        let why = match f & 0xf {
            1 => "is closed or not open for writing",
            2 => "lost its reader (the reader closed the pipe)",
            _ => "could not be written",
        };
        let _ = writeln!(std::io::stderr(), "wasmrt: error: {stream} {why}");
        if code == std::process::ExitCode::SUCCESS { std::process::ExitCode::FAILURE } else { code }
    }
}

use wasmrt_core::interp::{self, Instance, Value};
use wasmrt_core::module::{self, Extern, Module};
use wasmrt_core::types::ValType;
use wasmrt_core::features::{Feature, Features};
use wasmrt_core::interp::ResourceLimits;
use wasmrt_core::pin::{self, Action, Mode};
// 🔒 `validate` (the `Features::all()` shorthand) is deliberately NOT imported here: every CLI
// path judges a module under `flags.features`, and an unqualified `validate` is how two of them
// came to ignore it.
use wasmrt_core::validate::ValidateError;

fn main() -> ExitCode {
    out::init();
    let code = run_main();
    out::finish(code)
}

fn run_main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        // No arguments is a usage error, not a request for the version: `interop.md` §2.3 makes
        // bad arguments non-zero, and wazmrt exits 1 here (measured 2026-09-19). This printed the
        // version and exited 0.
        None => {
            print_help();
            ExitCode::FAILURE
        }
        Some("-v" | "--version") => {
            println!(
                "wasmrt {} (abi {})",
                wasmrt_core::VERSION,
                wasmrt_core::abi_version()
            );
            ExitCode::SUCCESS
        }
        Some("-h" | "--help") => {
            print_help();
            ExitCode::SUCCESS
        }
        Some("run") => run_export(&args[2..]),
        Some("wasi") => run_wasi_module(&args[2..]),
        Some("wat") => assemble_wat(&args[2..]),
        Some("wast") => run_wast(&args[2..]),
        Some("pin") => pin_modules(&args[2..]),
        // A bare module path, optionally preceded by host flags (`wasmrt --features mvp m.wasm f`).
        // An unrecognised flag here is reported by the flag parser itself, as `unknown flag`.
        Some(_) => run_bare(&args[1..]),
    }
}

/// Does `a` have the SHAPE of a flag? `-` alone (stdin by convention) and `--` (end of host flags)
/// are not flags.
fn is_flag(a: &str) -> bool {
    a.starts_with('-') && a != "-" && a != "--"
}

/// 🔒 **`interop.md` §2.4a — the UNKNOWN-FLAG rule (owner, 2026-09-19).** A flag-shaped argument in a
/// HOST-FLAG position that this command does not recognise stops the run: stderr says `unknown flag`
/// and names it, and the exit status is 1. Host-flag positions are everything before the module path,
/// the leading run of flags immediately after it, and — for a command with no guest argv (`wat`,
/// `wast`, summarize) — every argument. Guest positions (after `--`, or after the first non-flag
/// argument that follows the path) are never examined.
///
/// ⚠️ One exception, decided with the rule: **a single-dash token immediately after the module path is
/// the GUEST's**, because every host flag that can appear there is double-dash. No heuristic goes with
/// it — a `-dir` typo of `--dir` reaches the guest silently, which the owner chose over a "looks like"
/// warning that would guess.
///
/// Measured before this existed: an unknown flag was SILENTLY IGNORED after the path on summarize, in
/// `wast` and in `wat`, and misreported as "cannot read `--x`" in front of a path. Both runtimes.
fn unknown_flag(arg: &str, guest_hint: bool) -> ExitCode {
    if guest_hint {
        eprintln!("wasmrt: unknown flag `{arg}` (use `--` to pass it to the guest)");
    } else {
        eprintln!("wasmrt: unknown flag `{arg}`");
    }
    ExitCode::FAILURE
}

/// Bytes that entered this process **once**, with the digest of exactly those bytes.
///
/// 🔒 **Load-once is a TYPE here, not a discipline** (`cmem/security-model.md` §4). Every path that
/// EXECUTES demands a `Loaded`, and the only way to make one is [`load_module`] — so re-reading a
/// path cannot produce the value the execute path requires, and the digest the gate checks is taken
/// at the single point where the bytes enter. A digest re-derived by reopening the file is a digest
/// of whatever the file says *now*, which is the TOCTOU hole this closes by construction
/// (`interop.md` §3.1).
///
/// ⚠️ For `.wat` the bytes are the **ASSEMBLED** module, not the source text — that is what runs, so
/// that is what is hashed, and `wasmrt pin` must hash the same thing or a pinned `.wat` never matches.
struct Loaded {
    path: String,
    bytes: Vec<u8>,
    digest: pin::Digest,
}

/// Read a module and hash it, once. `.wat` is assembled first (see [`Loaded`]).
fn load_module(path: &str) -> Result<Loaded, String> {
    let bytes = read_module_bytes(path)?;
    Ok(Loaded { digest: pin::hash(&bytes), path: path.to_string(), bytes })
}

/// Read a `.wast` script and hash **the script bytes**.
///
/// ⚠️⚠️ **A `.wast` MUST be gated, and this is the bypass that shipped in the sibling runtime**
/// (`interop.md` §3.1): a script instantiates and invokes the modules it contains, including
/// `(module binary "…")` raw payloads, so an unpinned script ran arbitrary wasm **even under a
/// root-owned `# mode: enforce`**. Any wasm can be wrapped in a `.wast` and the attacker picks the
/// extension, so the bypass needs no privilege. Hashing the script authorizes exactly what it can run.
fn load_script(path: &str) -> Result<Loaded, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    Ok(Loaded { digest: pin::hash(&bytes), path: path.to_string(), bytes })
}

/// Every host flag one run of arguments carried. Host flags are recognised **only** in a host-flag
/// position (`interop.md` §2.4a); everything else belongs to the guest.
#[derive(Debug, Default, Clone)]
struct HostFlags {
    preopens: Vec<Preopen>,
    /// `--preload NAME=PATH` (contract v51): modules instantiated first, in order, whose exports the main module
    /// (and each later preload) imports under `NAME`, as `wasmtime run --preload` does.
    preloads: Vec<(String, String)>,
    allow_symlink: bool,
    env: Vec<(String, String)>,
    max_memory: Option<usize>,
    max_table_elems: Option<usize>,
    /// `--max-gc-bytes <size>` (letter H47, 5.0.0): the GC objects' charged bytes (8 an object plus the fields' declared widths).
    max_gc_bytes: Option<usize>,
    /// `--max-iterations <count>`; `0` means unlimited at the CLI.
    max_iterations: Option<u64>,
    features: Option<Features>,
    verify: VerifyFlags,
}

impl HostFlags {
    /// Combine the run before the module path with the run immediately after it.
    fn merge(mut self, other: HostFlags) -> HostFlags {
        self.preopens.extend(other.preopens);
        self.preloads.extend(other.preloads);
        self.env.extend(other.env);
        self.allow_symlink |= other.allow_symlink;
        self.max_memory = self.max_memory.or(other.max_memory);
        self.max_table_elems = self.max_table_elems.or(other.max_table_elems);
        self.max_gc_bytes = self.max_gc_bytes.or(other.max_gc_bytes);
        self.max_iterations = self.max_iterations.or(other.max_iterations);
        // `--features` is refused after the path, so at most one run can carry it.
        self.features = self.features.or(other.features);
        self.verify = VerifyFlags {
            pins: self.verify.pins.or(other.verify.pins),
            // Two spellings of a policy RAISE, never lower.
            verify: match (self.verify.verify, other.verify.verify) {
                (Some(x), Some(y)) => Some(pin::stricter(x, y)),
                (x, y) => x.or(y),
            },
            opt_out: self.verify.opt_out || other.verify.opt_out,
        };
        self
    }

    /// The instantiation ceilings this command line asks for.
    fn limits(&self) -> ResourceLimits {
        let mut l = ResourceLimits::defaults();
        if let Some(m) = self.max_memory {
            l.max_memory_bytes = m;
        }
        if let Some(t) = self.max_table_elems {
            l.max_table_elems = t;
        }
        if let Some(g) = self.max_gc_bytes {
            l.max_gc_bytes = g;
        }
        if let Some(n) = self.max_iterations {
            l.max_iterations = n;
        }
        l
    }
}

/// The verification flags, recognised **only in a leading run of host flags** — never in guest argv.
#[derive(Debug, Default, Clone)]
struct VerifyFlags {
    /// `--pins <path>`: a different pin set. Ignored under a root `enforce`.
    pins: Option<String>,
    /// `--verify off|warn|enforce`: may only RAISE the DB's policy.
    verify: Option<Mode>,
    /// `--no-verify` / `--yes`.
    opt_out: bool,
}

/// The environment the guest sees: ONLY the `--env KEY=VALUE` variables, in order, nothing from the
/// host (contract v35, §5 #13, owner 2026-10-24). A guest reaches only what it is granted, and a
/// process environment carries secrets. *(Until v35 the guest inherited the whole host
/// environment, with `--env` layered on top.)*
///
/// ⚠️ A repeated KEY replaces the earlier entry in place (last wins), never a second entry: WASI
/// hands the guest a flat list, and two entries for one key is a shape no libc expects — `getenv`
/// would return whichever the implementation happened to find.
fn guest_env(overrides: &[(String, String)]) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = Vec::new();
    for (k, v) in overrides {
        match env.iter_mut().find(|(ek, _)| ek == k) {
            Some(slot) => slot.1 = v.clone(),
            None => env.push((k.clone(), v.clone())),
        }
    }
    env
}

/// A byte/count size: a plain number, or one with a `K`/`M`/`G` suffix (`512M`, `2G`).
fn parse_size(s: &str) -> Option<usize> {
    let t = s.trim();
    let (digits, mult) = match t.as_bytes().last()? {
        b'k' | b'K' => (&t[..t.len() - 1], 1024usize),
        b'm' | b'M' => (&t[..t.len() - 1], 1024 * 1024),
        b'g' | b'G' => (&t[..t.len() - 1], 1024 * 1024 * 1024),
        _ => (t, 1),
    };
    digits.trim().parse::<usize>().ok()?.checked_mul(mult)
}

/// Split a `--dir` spec into (host, guest).
///
/// 🔒 **Both separators, because this is a live swappability break** (`interop.md` §2.2): wazmrt
/// spells it `<host>:<guest>`, wasmrt `<host>::<guest>`. `::` is preferred and tried first; a single
/// `:` is honoured when it is not a Windows drive letter, which is why wasmrt chose the doubled form
/// in the first place (`--dir C:\data:/data`). Converging on one spelling would break working
/// command lines of the other runtime, so both accept both.
fn split_preopen(spec: &str) -> (String, String) {
    if let Some((h, g)) = spec.split_once("::") {
        return (h.to_string(), g.to_string());
    }
    if let Some(idx) = spec.rfind(':') {
        let (host, rest) = spec.split_at(idx);
        let guest = &rest[1..];
        let is_drive_letter =
            host.len() == 1 && host.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
        if !host.is_empty() && !guest.is_empty() && !is_drive_letter {
            return (host.to_string(), guest.to_string());
        }
    }
    (spec.to_string(), spec.to_string())
}

/// The GRAMMAR of a `--dir` / `--ro-dir` host half (`interop.md` §2.2, owner v27, 2026-09-21).
///
/// 🔒 **A relative host path must say so**: `.`, `..`, or a path starting `./` or `../` (and
/// `.\` / `..\` on Windows). A rooted `/p` is absolute everywhere. On **Windows only**, a drive
/// followed by a separator (`C:/p`, `C:\p`, bare `x:/`) and a UNC path (`\\srv\share`) are
/// absolute too. Everything else is a SYNTAX error, rc 1, **before the filesystem is touched**:
/// a bare `data` (write `./data`), and a drive-relative `C:` or `C:Users` (write `C:/Users`).
///
/// Why a grammar rather than a resemblance rule: once a bare `data` is not a legal spelling, a
/// leading `<letter>:` is a drive *by grammar*, so the old "is it a drive letter?" guess (§5 #10,
/// which v14's "no looks like" put in doubt) is no longer needed to read `--dir x:/` — and the
/// drive forms stop applying on Linux and macOS, where they never meant anything.
///
/// Measured against wazmrt before it was written (2026-10-23), case by case: `data`, `data:/m`,
/// `data::/m`, `data/../data`, `~/x`, `C:` and `C:Users` refused; `./data`, `.\data`, `.`, `..`,
/// `..\sib`, `/`, absolute `C:\…` and `C:/…` forms, `x:/`, `X:\` and `\\localhost\c$` accepted.
// platform: win-x64 win-arm64 — `.\`, drive and UNC forms are paths here only (cmem/platforms.md)
fn check_host_path(host: &str) -> Result<(), String> {
    let b = host.as_bytes();
    let relative = host == "."
        || host == ".."
        || host.starts_with("./")
        || host.starts_with("../")
        || (cfg!(windows) && (host.starts_with(".\\") || host.starts_with("..\\")));
    if relative || host.starts_with('/') {
        return Ok(());
    }
    if cfg!(windows) {
        if host.starts_with("\\\\") {
            return Ok(());
        }
        if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            if matches!(b.get(2), Some(b'/' | b'\\')) {
                return Ok(());
            }
            return Err(format!(
                "--dir '{host}': drive-relative — a drive needs a separator after the colon, \
                 as in '{}:/{}'",
                &host[..1],
                &host[2..]
            ));
        }
    }
    Err(format!(
        "--dir '{host}': a relative host path must start with './' or '../' — write './{host}'"
    ))
}

/// Parse a `--features` list: items separated by commas, `name` to enable and `-name` to disable.
///
/// 🔒 **Contract v37 (2026-10-24): binaryang D2's names AND meanings**, as the sibling runtime takes
/// them, so one list means one thing under both:
/// * **Seed**: a list containing any SIGNED item starts from `all`; a list of bare names starts from
///   NOTHING (every feature off, `mutable-globals` included).
/// * **Presets** set the whole set outright: D2's `wasm1`, `wasm2`, `wasm3`, `all` (generated,
///   [`Features::from_preset`]), plus `mvp` (nothing on), `lime1`, and `-all` (nothing on). A signed
///   preset other than `-all` is refused, as the sibling refuses it.
/// * **Names** are D2's `cli` spellings (and wasmrt's older ones, which the sibling also takes).
///   `annotations`, `code-metadata` and `compact-imports` are accepted and switch nothing.
/// * **wasm-tools-only names are deprecated aliases**, with a warning: `floats` (nothing: floats are
///   WebAssembly 1.0), `bulk-memory-opt` → bulk-memory, `legacy-exceptions` → exceptions,
///   `call-indirect-overlong` → reference-types, `gc-types` → gc, `mutable-global` → mutable-globals.
/// * **No feature set is refused**: D2's `requires` is recorded, not enforced, and each instruction
///   and type is gated by what it needs. *(Until 2026-10-24 an "incoherent" set was refused here, so
///   `--features exception-handling` alone failed, because it left reference-types off.)*
fn parse_features(list: &str) -> Result<Features, String> {
    let items: Vec<&str> = list.split(',').map(str::trim).collect();
    if items.iter().any(|i| i.is_empty()) {
        return Err(String::from("--features: empty item"));
    }
    let mut f = if items.iter().any(|i| i.starts_with('-')) {
        Features::all()
    } else {
        Features::mvp()
    };
    for item in items {
        let (on, name) = match item.strip_prefix('-') {
            Some(rest) => (false, rest),
            None => (true, item),
        };
        let key = name.to_ascii_lowercase().replace('-', "_");
        // Presets: the whole set, outright. `-all` is the one signed spelling.
        let preset = match key.as_str() {
            "all" if !on => Some(Features::mvp()),
            "mvp" | "lime1" | "wasm1" | "wasm2" | "wasm3" | "all" if !on => {
                return Err(format!("--features: unknown proposal '{item}' (a preset cannot be subtracted; only `-all` is signed)"));
            }
            "mvp" => Some(Features::mvp()),
            "lime1" => Some(lime1()),
            other => Features::from_preset(other),
        };
        if let Some(p) = preset {
            f = p;
            continue;
        }
        // Deprecated wasm-tools-only names (contract v37): an alias, or nothing, with a warning.
        let deprecated = match key.as_str() {
            "floats" => Some(None),
            "bulk_memory_opt" => Some(Some(Feature::BulkMemory)),
            "legacy_exceptions" => Some(Some(Feature::Exceptions)),
            "call_indirect_overlong" => Some(Some(Feature::ReferenceTypes)),
            "gc_types" => Some(Some(Feature::Gc)),
            "mutable_global" => Some(Some(Feature::MutableGlobals)),
            _ => None,
        };
        if let Some(target) = deprecated {
            match target {
                Some(t) => {
                    eprintln!("wasmrt: warning: --features: '{name}' is a deprecated wasm-tools name; it means '{t}'");
                    f.set(t, on);
                }
                None => eprintln!(
                    "wasmrt: warning: --features: '{name}' is a deprecated wasm-tools name; floats are WebAssembly 1.0, so it switches nothing"
                ),
            }
            continue;
        }
        match key.as_str() {
            // D2 features that switch nothing in a runtime: accepted by name (contract v37).
            "annotations" | "code_metadata" | "compact_imports" => {}
            // ⚠️ The sibling gates multiple TABLES separately; wasmrt does not model it as its own
            // proposal (reference-types brings it). Recognised so a wazmrt command line still runs,
            // and said out loud rather than silently ignored — `interop.md` records the divergence.
            "multi_table" => eprintln!(
                "wasmrt: warning: `multi_table` is not a separate proposal here (reference-types \
                 carries it); the item had no effect"
            ),
            other => match Feature::from_name(other) {
                Some(feat) => f.set(feat, on),
                None => {
                    let known: Vec<&str> = Feature::ALL.iter().map(|x| x.name()).collect();
                    return Err(format!(
                        "--features: unknown proposal '{name}'\n  presets: all, wasm1, wasm2, wasm3, mvp, lime1, -all\n  known: {}",
                        known.join(", ")
                    ));
                }
            },
        }
    }
    Ok(f)
}

/// The `lime1` preset (contract v37, as the sibling defines it): WebAssembly 1.0 plus mutable
/// globals, sign extension, non-trapping float→int, multi-value, bulk memory and extended constant
/// expressions.
fn lime1() -> Features {
    let mut f = Features::mvp();
    for feat in [
        Feature::MutableGlobals,
        Feature::SignExtension,
        Feature::SaturatingFloatToInt,
        Feature::MultiValue,
        Feature::BulkMemory,
        Feature::ExtendedConst,
    ] {
        f.set(feat, true);
    }
    f
}

/// Where a pin DB lives. 🔒 **One SHARED path, named for the deployment both runtimes ship inside**
/// (owner, 2026-09-19; `interop.md` §3.3): if each runtime read its own path, swapping the binary
/// would find no DB, compute `armed = false` and **silently run everything** — a security downgrade
/// with no error, the worst class this project tracks. The per-runtime paths stay readable as a
/// fallback, and the SIBLING's path is checked purely so a swap cannot disarm in silence.
fn db_paths() -> (Vec<String>, String) {
    // platform: win-x64 win-arm64 — `%ProgramData%\…\pins`; every other ID — `/etc/…/pins`
    // (cmem/platforms.md; the shared path is a contract surface, interop.md §3.3).
    #[cfg(windows)]
    {
        let base = std::env::var("ProgramData").unwrap_or_else(|_| String::from("C:\\ProgramData"));
        (
            std::vec![format!("{base}\\wasmtk\\pins"), format!("{base}\\wasmrt\\pins")],
            format!("{base}\\wazmrt\\pins"),
        )
    }
    #[cfg(not(windows))]
    {
        (
            std::vec![String::from("/etc/wasmtk/pins"), String::from("/etc/wasmrt/pins")],
            String::from("/etc/wazmrt/pins"),
        )
    }
}

/// The DB this run is governed by: its path and its text, or `None` when nothing is installed.
///
/// ⚠️ **A swap must never disarm SILENTLY.** When none of our paths has a DB but the sibling's does,
/// that is said out loud — the operator pinned modules for a runtime they have just swapped out, and
/// treating that as "unarmed" is exactly the failure §3.3 calls the most dangerous row in the file.
fn resolve_default_db() -> Result<Option<(String, String)>, String> {
    let (ours, sibling) = db_paths();
    match choose_db(&ours, &sibling, |p| std::path::Path::new(p).exists()) {
        // ⚠️⚠️ PRESENT BUT UNREADABLE IS NOT ABSENT. This was `.ok()`, so a root-owned `0600` DB
        // (or a `0700` parent) read as "no DB" → `armed = false` → **everything ran unverified,
        // with no message**. That is the fail-OPEN mirror of the malformed-DB rule, which fails
        // closed. An administrator installed a policy; being unable to read it is a refusal, not
        // a licence.
        DbChoice::Use(path) => read_db_file(&path).map(|t| t.map(|text| (path, text))),
        DbChoice::NoneButSiblingHasOne => {
            eprintln!(
                "wasmrt: warning: a pin DB exists at {sibling} but not at {} — \
                 verification is NOT armed (move or copy it to the shared path)",
                ours[0]
            );
            Ok(None)
        }
        DbChoice::None => Ok(None),
    }
}

/// Which DB a run is governed by — the decision alone, with no I/O, so the one case that matters
/// can be tested.
#[derive(Debug, PartialEq, Eq)]
enum DbChoice {
    /// Read this one.
    Use(String),
    /// Nothing of ours, but the SIBLING runtime has one. ⚠️ **This is the case the owner's decision
    /// exists for**: an operator pinned modules for the runtime they just swapped out, and treating
    /// that as "unarmed" would disable verification with no message at all.
    NoneButSiblingHasOne,
    /// Nothing anywhere: an unarmed build, which runs everything by design.
    None,
}

fn choose_db(ours: &[String], sibling: &str, exists: impl Fn(&str) -> bool) -> DbChoice {
    if let Some(p) = ours.iter().find(|p| exists(p)) {
        return DbChoice::Use(p.clone());
    }
    if exists(sibling) {
        return DbChoice::NoneButSiblingHasOne;
    }
    DbChoice::None
}

/// Read one pin DB. **Absent is fine; unreadable is not.**
///
/// ⚠️⚠️ This was `.ok()`, which made the two indistinguishable: a root-owned `0600` DB, or a `0700`
/// parent, read as "no DB" → `armed = false` → **everything ran unverified, with no message.** That
/// is fail-OPEN, the mirror of the malformed-DB rule which fails closed. An administrator who
/// installs a policy the runtime then cannot read has not granted permission to skip it.
fn read_db_file(path: &str) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read the pin DB {path}: {e}")),
    }
}

/// Authorize the bytes that are about to run. `true` to proceed.
///
/// 🔒 **Runs BEFORE validation** (`interop.md` §3.2): authorization first, so an unauthorized module
/// is refused as *unauthorized* rather than parsed, type-checked and reported on.
/// 🔒 **Never gates a pure inspect path** — `wasmrt <file>` summarizes and is not gated.
fn verify_gate(loaded: &Loaded, flags: &VerifyFlags) -> bool {
    // The root-owned DB is read FIRST, because it declares the policy that decides whether the
    // user's own flags are allowed to matter at all.
    let default_db = match resolve_default_db() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("wasmrt: {e}");
            eprintln!("wasmrt: refusing to run {} unverified", loaded.path);
            return false;
        }
    };
    let root_mode = default_db.as_ref().and_then(|(_, t)| pin::mode_from_db(t));
    let root_enforces = root_mode == Some(Mode::Enforce);

    // Under a root `enforce`, BOTH the pin set and the policy come from root: redirecting with
    // `--pins` or lowering with `--verify` is ignored (§3.4).
    let (db_path, db_text) = match (&flags.pins, root_enforces, &default_db) {
        (Some(p), false, _) => match std::fs::read_to_string(p) {
            Ok(t) => (p.clone(), Some(t)),
            Err(e) => {
                eprintln!("wasmrt: cannot read pin DB {p}: {e}");
                return false;
            }
        },
        (_, _, Some((p, t))) => (p.clone(), Some(t.clone())),
        _ => (db_paths().0[0].clone(), None),
    };

    let mut explicit = root_mode;
    if !root_enforces {
        // A user-supplied source may only RAISE: an `off` from a redirected DB or from `--verify`
        // must not turn an armed default-deny into a run.
        for m in [db_text.as_deref().and_then(pin::mode_from_db), flags.verify]
            .into_iter()
            .flatten()
            .filter(|m| *m != Mode::Off)
        {
            explicit = Some(explicit.map_or(m, |e| pin::stricter(e, m)));
        }
    }

    // Armed = a pin DB is present. (A root signing key would also arm it; signatures stay
    // design-only, so presence of a DB is the whole test today — and an unarmed build runs
    // everything, which makes "costs nothing when unarmed" structural.)
    let armed = db_text.is_some();
    let pinned = match &db_text {
        Some(t) => match pin::Db::parse(t) {
            Ok(db) => db.contains(&loaded.digest),
            // ⚠️ FAIL LOUD: a mangled DB is never treated as an empty allow-list, because that
            // makes a pinned module look "not in the list" — which reads as an attack.
            Err(e) => {
                eprintln!("wasmrt: pin DB {db_path} is malformed: {e}");
                return false;
            }
        },
        None => false,
    };

    let tty = {
        use std::io::IsTerminal;
        std::io::stdin().is_terminal()
    };
    match pin::decide(explicit, pinned, flags.opt_out, tty, armed) {
        Action::Run => {
            // An override that WOULD have blocked is never silent.
            if armed && !pinned && flags.opt_out && explicit != Some(Mode::Off) {
                eprintln!(
                    "wasmrt: warning: {} is NOT pinned and is running UNVERIFIED (sha256 {})",
                    loaded.path,
                    pin::to_hex(&loaded.digest)
                );
            }
            true
        }
        Action::Prompt => {
            eprint!(
                "wasmrt: {} is not pinned (sha256 {}, db {db_path}). Run it anyway? [y/N] ",
                loaded.path,
                pin::to_hex(&loaded.digest)
            );
            use std::io::Write;
            let _ = std::io::stderr().flush();
            let mut answer = String::new();
            if std::io::stdin().read_line(&mut answer).is_err() {
                return false;
            }
            matches!(answer.trim(), "y" | "Y" | "yes" | "YES")
        }
        Action::Deny => {
            eprintln!(
                "wasmrt: refusing to run {}: not in the pin DB\n  sha256 {}\n  db     {db_path}\n  policy {}",
                loaded.path,
                pin::to_hex(&loaded.digest),
                match explicit {
                    Some(Mode::Enforce) => "enforce (root-owned; --no-verify cannot override it)",
                    Some(Mode::Warn) => "warn, and no terminal to ask at",
                    Some(Mode::Off) => "off",
                    None => "armed by the presence of a pin DB",
                }
            );
            false
        }
    }
}

/// `wasmrt pin <file|dir> [--db <path>]` — approve modules by appending their digests.
///
/// Hashes the **assembled** bytes for `.wat`, exactly as the gate does, or a pinned `.wat` would
/// never match. One unreadable file warns and is skipped rather than aborting a whole bundle.
fn pin_modules(rest: &[String]) -> ExitCode {
    let mut targets: Vec<String> = Vec::new();
    let mut db: Option<String> = None;
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--db" => {
                let Some(v) = rest.get(i + 1) else {
                    eprintln!("wasmrt: --db needs a path");
                    return ExitCode::FAILURE;
                };
                db = Some(v.clone());
                i += 2;
            }
            other if is_flag(other) => return unknown_flag(other, false),
            other => {
                targets.push(other.to_string());
                i += 1;
            }
        }
    }
    if targets.is_empty() {
        eprintln!("wasmrt: usage: wasmrt pin <file|dir>... [--db <path>]");
        return ExitCode::FAILURE;
    }


    let mut files: Vec<std::path::PathBuf> = Vec::new();
    for t in &targets {
        let p = std::path::Path::new(t);
        if p.is_dir() {
            collect_modules(p, &mut files);
        } else {
            files.push(p.to_path_buf());
        }
    }
    files.sort();
    files.dedup(); // the same path named twice in one run is pinned once (review B1)

    let mut lines = String::new();
    let mut n = 0usize;
    for f in &files {
        let name = f.to_string_lossy().to_string();
        // A name is written into the DB as text, one entry per line: a control character in it (a newline, on
        // Unix) would split it into lines of its own — a forged pin or a `# mode:` line the user never wrote
        // (review S1, 2026-11-24). Such a file is skipped, before anything is printed or written. So is one with a
        // Unicode line or paragraph separator (U+2028, U+2029): wasmrt reads the DB by `\n`, but wazmrt shares it, and
        // a reader that splits on them would see a forged line (release review, 2026-11-25).
        if name.chars().any(|c| c.is_control() || c == '\u{2028}' || c == '\u{2029}') {
            eprintln!("wasmrt: warning: skipping {name:?}: a control character or line separator in its name");
            continue;
        }
        match load_module(&name) {
            Ok(l) => {
                lines.push_str(&format!("{}  {name}\n", pin::to_hex(&l.digest)));
                n += 1;
            }
            // One bad file must not abort a bundle.
            Err(e) => eprintln!("wasmrt: warning: skipping {name}: {e}"),
        }
    }
    if n == 0 {
        eprintln!("wasmrt: nothing to pin");
        return ExitCode::FAILURE;
    }
    // The lines are PRINTED (as wazmrt prints them, `interop.md` §2.1); with a DB named, only once they are recorded,
    // so a run that fails to record them prints none (review note, 2026-11-24).
    let Some(db_path) = db else {
        print!("{lines}");
        return ExitCode::SUCCESS;
    };
    // The DB is a regular file, or does not exist yet: a device (`NUL`) or a directory "pinned" nothing.
    match std::fs::metadata(&db_path) {
        Ok(m) if m.is_file() => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        _ => {
            eprintln!("wasmrt: pin DB {db_path} is not a regular file");
            return ExitCode::FAILURE;
        }
    }
    // The DB's directory must exist: creating it made a mistyped `--db` path a new directory tree (wazmrt refuses too).
    if let Some(parent) = std::path::Path::new(&db_path).parent().filter(|p| !p.as_os_str().is_empty())
        && !parent.is_dir() {
            eprintln!("wasmrt: pin DB directory {parent:?} does not exist");
            return ExitCode::FAILURE;
        }
    // The DB's own file — through a symlink — is what the lock and its temporary files are keyed on, so two names
    // for one DB share one lock (security re-review, 2026-11-24).
    let real_db = match resolve_link(std::path::Path::new(&db_path)) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("wasmrt: cannot write {db_path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    // Held until this function returns: the read, the check and the write below are one step.
    let _lock = match PinLock::acquire(&real_db) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("wasmrt: {e}");
            return ExitCode::FAILURE;
        }
    };
    // A temporary file a killed run left beside the DB is removed: under the lock no other run is writing one.
    remove_dead_temps(&real_db);
    // Only a MISSING DB starts empty: one that exists but cannot be read (a UTF-16 file, a permission error) is
    // refused, not overwritten with just the new lines (review H2, 2026-11-24).
    // Read from the file resolved once, above, as the lock and the write are: a symlink retargeted between two
    // resolutions made `pin` read one DB and rewrite another (release re-review).
    let existing = match std::fs::read_to_string(&real_db) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => {
            eprintln!("wasmrt: cannot read pin DB {db_path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    // Parse what is there before appending: writing into a DB we cannot read would corrupt it
    // further, and the gate fails closed on a malformed DB.
    if !existing.is_empty()
        && let Err(e) = pin::Db::parse(&existing) {
            eprintln!("wasmrt: pin DB {db_path} is malformed: {e}");
            return ExitCode::FAILURE;
        }
    // A line already in the DB (the same digest and path) is not appended again — pinning twice changed nothing
    // the gate reads, and only grew the file.
    let mut present: std::collections::HashSet<&str> = existing.lines().map(str::trim_end).collect();
    // `insert` is false for a line already seen — in the DB, or earlier in this run (review B1).
    let new_lines: Vec<&str> = lines.lines().filter(|l| present.insert(l.trim_end())).collect();
    let already = lines.lines().count() - new_lines.len();
    let mut out = existing.clone();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    for l in &new_lines {
        out.push_str(l);
        out.push('\n');
    }
    if !new_lines.is_empty()
        // to the file resolved once, above — the one the lock is keyed on (release review: resolved twice, a link
        // retargeted between the two escaped the lock)
        && let Err(e) = write_replacing(&real_db, out.as_bytes(), &pin_temp_tag(&real_db)) {
            eprintln!("wasmrt: cannot write {db_path}: {e}");
            return ExitCode::FAILURE;
        }
    print!("{lines}");
    if already == 0 {
        println!("pinned {n} module(s) into {db_path}");
    } else {
        println!("pinned {n} module(s) into {db_path} ({already} already present)");
    }
    ExitCode::SUCCESS
}

/// Every `.wasm` / `.wat` under `dir`, for `pin`'s directory form.
fn collect_modules(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    collect_modules_to(dir, out, 0);
}

/// The walk under `collect_modules`: a symlinked DIRECTORY is not entered (it could leave the named tree, or loop
/// back into it and recurse until the stack overflowed — review, 2026-11-24), and the depth is bounded.
fn collect_modules_to(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>, depth: u32) {
    if depth > 64 {
        eprintln!("wasmrt: warning: not descending past 64 directories at {dir:?}");
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        eprintln!("wasmrt: warning: cannot read directory {dir:?}");
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        // `DirEntry::file_type` does not follow a symlink: a link to a directory is neither entered nor pinned.
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            collect_modules_to(&p, out, depth + 1);
        } else if kind.is_symlink() && p.is_dir() {
            eprintln!("wasmrt: warning: not following the linked directory {p:?}");
        } else if p
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("wasm") || x.eq_ignore_ascii_case("wat"))
        {
            out.push(p);
        }
    }
}

/// One `--dir` / `--ro-dir` grant: the host directory, the name the guest sees, and
/// whether it is read-only.
#[derive(Debug, Clone)]
struct Preopen {
    host: String,
    guest: String,
    read_only: bool,
}

/// The host-flag names that are an ERROR when they appear in a GUEST position.
///
/// 🔒 `interop.md` §2.4a as amended by the owner (v26, v28; mirrored 2026-10-23). The list is
/// EXACT and measured, not derived: the eleven names wazmrt refused after the first guest word, rc 1
/// (2026-10-23), and since 5.0.0 a twelfth, `--max-gc-bytes` (letter H47; wazmrt refuses it too, measured
/// 2026-12-01, contract v43). It passes `--features` (its position rule is §2.4b's, and a guest's own
/// `--features mvp` must never narrow the language the HOST accepts), `--help`/`--version`/`-h`/
/// `-v` (first-argument-only, §2.4), and every `--name=value` spelling.
const GUEST_POSITION_REFUSED: &[&str] = &[
    "--dir",
    "--ro-dir",
    "--env",
    "--max-memory",
    "--max-table-elems",
    // The twelfth (letter H47, 5.0.0): a host ceiling like the two above, so refused in a guest position
    // as they are; wazmrt refuses it too (contract v43, measured 2026-12-01).
    "--max-gc-bytes",
    "--max-iterations",
    "--pins",
    "--verify",
    "--no-verify",
    "--yes",
    "--allow-symlink",
    // The thirteenth (contract v51, 2026-12-17): `--preload` loads and RUNS a module, so a misplaced one must not
    // vanish into the guest's argv either.
    "--preload",
];

/// Refuse a host flag written where only the **guest** would ever see it.
///
/// ⚠️⚠️ **This is the fail-open half, and it is why the function exists.** Host flags are
/// recognised positionally; anything outside those positions is the guest's argv. For a preopen a
/// misplacement fails closed (the grant is never made), but **for a restriction flag it fails
/// OPEN**: `--verify`, `--pins`, `--max-*` would be silently dropped, and the user who asked for a
/// bound would run without one. So `prog.wasm install --yes` is an error, and
/// `prog.wasm install -- --yes` is how a guest receives its own `--yes`.
///
/// 🔒 **EXACT names, never resemblance** (v14's "no looks like"): `--yess`, `--Yes` and `--dirs`
/// are the guest's, untouched. **Nothing after an explicit `--` is examined**: that marker is the
/// one unconditional hand-off.
///
/// ⚠️ This function WARNED and never refused until 2026-10-23, and it covered only `--dir`,
/// `--ro-dir` and `--allow-symlink`. The owner's v26/v28 made the refusal the rule; wasmrt
/// learned it in the v11–v31 contract mirror, by running both runtimes on the same command lines.
fn refuse_misplaced_host_flags(guest_argv: &[String]) -> Result<(), String> {
    for a in guest_argv {
        if a == "--" {
            return Ok(()); // everything past here is deliberately the guest's
        }
        if GUEST_POSITION_REFUSED.contains(&a.as_str()) {
            return Err(format!(
                "`{a}` came after a non-flag argument, so it would be passed to the GUEST and \
                 would NOT apply — host flags go before the module path or immediately after it \
                 (write `-- {a}` to give it to the guest)"
            ));
        }
    }
    Ok(())
}

/// Pull the `--dir` / `--ro-dir` / `--allow-symlink` flags off one run of arguments,
/// returning the preopens plus whatever is left.
///
/// `--dir <host>` maps the directory under its own name; `--dir <host>::<guest>` renames it
/// for the guest; `:` works too (`split_preopen`). The host half must satisfy
/// [`check_host_path`] (contract v27), checked here, before anything touches the filesystem.
///
/// Parsing stops at the first non-flag. ⚠️ An **unrecognised** `--flag` in a leading position
/// is an **error**, not a module path: treating it as the path is how a typo becomes
/// "cannot read '--dir'" instead of a usable message, and how a misplaced restriction flag
/// disappears silently.
///
/// `guest_follows` says whether the GUEST's argv begins where this run ends — true only for the run
/// immediately after the module path. It decides what a **single-dash** token means there
/// (`interop.md` §2.4a, owner 2026-09-19): every host flag in this position is double-dash, so a
/// single-dash token cannot be one and is simply the guest's (`prog.wasm -la`). Before the path, or
/// in a command with no guest argv, there is no guest to own it, so it is an unknown flag.
fn take_dir_flags(
    args: &[String],
    guest_follows: bool,
) -> Result<(HostFlags, &[String]), String> {
    let mut hf = HostFlags::default();
    let mut vf = VerifyFlags::default();
    let mut i = 0;
    while i < args.len() {
        // A valueless flag, so it is handled before the ones that consume an argument.
        if args[i] == "--allow-symlink" {
            hf.allow_symlink = true;
            i += 1;
            continue;
        }
        // 🔒 **`--features` goes BEFORE the module, and anywhere else is an ERROR** (owner,
        // 2026-09-19; the sibling runtime already refuses it the same way). It selects the language
        // the module is DECODED and VALIDATED against, so by the time the path has been read the
        // decision has been made — accepting it afterwards would silently ignore it, which is the
        // failure mode this rule exists to prevent. Stated in the usage line and in `--help`.
        //
        // 🆕 `--features=<list>` is the same flag (2026-10-23). It is the ONE `=` spelling the
        // sibling accepts — measured: every other `--flag=value` is refused by both runtimes — and
        // wasmrt refused it as an unknown flag, so `wazmrt --features=mvp m.wasm` ran there and
        // failed here. Found while mirroring the contract (§2.4b's own table spells it).
        let eq_list = args[i].strip_prefix("--features=");
        if args[i] == "--features" || eq_list.is_some() {
            if guest_follows {
                return Err(format!("`{}` must come BEFORE the module path", args[i]));
            }
            let (v, used) = match eq_list {
                Some(v) => (v, 1),
                None => match args.get(i + 1) {
                    Some(v) => (v.as_str(), 2),
                    None => return Err(String::from("--features needs a list")),
                },
            };
            hf.features = Some(parse_features(v)?);
            i += used;
            continue;
        }
        if args[i] == "--env" {
            let Some(v) = args.get(i + 1) else {
                return Err(String::from("--env needs KEY=VALUE"));
            };
            // `KEY=VALUE` with a NON-EMPTY KEY (v35, §5 #13): `=x` names no variable at all.
            let Some((k, val)) = v.split_once('=').filter(|(k, _)| !k.is_empty()) else {
                return Err(format!("--env {v}: expected KEY=VALUE with a non-empty KEY"));
            };
            hf.env.push((k.to_string(), val.to_string()));
            i += 2;
            continue;
        }
        if args[i] == "--preload" {
            let Some(v) = args.get(i + 1) else {
                return Err(String::from("--preload needs NAME=PATH"));
            };
            // The NAME is the import module name; both halves must be non-empty (wasmtime refuses the same).
            let Some((name, path)) = v.split_once('=').filter(|(n, p)| !n.is_empty() && !p.is_empty()) else {
                return Err(format!("--preload {v}: expected NAME=PATH"));
            };
            hf.preloads.push((name.to_string(), path.to_string()));
            i += 2;
            continue;
        }
        if args[i] == "--max-iterations" {
            let Some(v) = args.get(i + 1) else {
                return Err(String::from("--max-iterations needs a count"));
            };
            // `0` is UNLIMITED at the CLI. (The C ABI keeps the default for 0 instead — a library
            // embedder does not get to remove the bound by passing zero.)
            let Some(n) = parse_size(v).map(|n| n as u64) else {
                return Err(format!("--max-iterations {v}: expected a count like 1G or 0"));
            };
            hf.max_iterations = Some(n);
            i += 2;
            continue;
        }
        if args[i] == "--max-memory" || args[i] == "--max-table-elems" || args[i] == "--max-gc-bytes" {
            let Some(v) = args.get(i + 1) else {
                return Err(format!("{} needs a size", args[i]));
            };
            let Some(n) = parse_size(v) else {
                return Err(format!("{} {v}: expected a size like 512M or 2G", args[i]));
            };
            match args[i].as_str() {
                "--max-memory" => hf.max_memory = Some(n),
                "--max-table-elems" => hf.max_table_elems = Some(n),
                _ => hf.max_gc_bytes = Some(n),
            }
            i += 2;
            continue;
        }
        // 🔒 The VERIFICATION flags, and the region rule is the point (`interop.md` §2.4): they are
        // recognised only here, in a run of host flags — never in the guest's argv. Scanning
        // "everything before `--`" is not enough, because the common WASI form has no `--` at all
        // (`prog.wasm install --yes`), so the guest's own arguments would be searched and a `--yes`
        // meant for the guest would **silently disable verification**. wazmrt paid for that one.
        if args[i] == "--no-verify" || args[i] == "--yes" {
            vf.opt_out = true;
            i += 1;
            continue;
        }
        if args[i] == "--verify" {
            let Some(v) = args.get(i + 1) else {
                return Err(String::from("--verify needs off|warn|enforce"));
            };
            // ⚠️ A typo is an ERROR, never a default: `--verify enfroce` must fail rather than
            // silently mean `off` (§3.5, the same reasoning as the `# mode:` rule).
            let Some(m) = pin::parse_mode(&v.to_ascii_lowercase()) else {
                return Err(format!("--verify {v}: expected off, warn or enforce"));
            };
            vf.verify = Some(vf.verify.map_or(m, |old| pin::stricter(old, m)));
            i += 2;
            continue;
        }
        if args[i] == "--pins" {
            let Some(v) = args.get(i + 1) else {
                return Err(String::from("--pins needs a path"));
            };
            vf.pins = Some(v.clone());
            i += 2;
            continue;
        }
        // `--` ends host flags: everything after it belongs to the guest, verbatim.
        if args[i] == "--" {
            hf.verify = vf;
            return Ok((hf, &args[i..]));
        }
        let ro = match args[i].as_str() {
            "--dir" => false,
            "--ro-dir" => true,
            // ⚠️ An unrecognised `--flag` is an ERROR, not the module path. Falling through
            // made `wasmrt wasi --typo x.wasm` report "cannot read '--typo'", and — the half
            // that matters — let a misplaced restriction flag vanish without a word.
            other if other.starts_with("--") => {
                return Err(format!("unknown flag `{other}` (use `--` to pass it to the guest)"));
            }
            // A single-dash token: the guest's where a guest follows, an unknown flag otherwise.
            other if is_flag(other) && !guest_follows => {
                return Err(format!("unknown flag `{other}`"));
            }
            _ => break,
        };
        let Some(spec) = args.get(i + 1) else {
            return Err(format!("{} needs a directory", args[i]));
        };
        let (host, guest) = split_preopen(spec);
        check_host_path(&host)?;
        hf.preopens.push(Preopen { host, guest, read_only: ro });
        i += 2;
    }
    hf.verify = vf;
    Ok((hf, &args[i..]))
}

/// `wasmrt wasi <file.wasm> [args...]` — run a WASI preview-1 program's `_start`.
///
/// Exits with the guest's `proc_exit` code when it calls one, so shell pipelines see the
/// status the program intended.
fn run_wasi_module(rest: &[String]) -> ExitCode {
    run_wasi_argv(rest)
}

/// `wasmrt wasi …` and the bare-path WASI form share this.
fn run_wasi_argv(rest: &[String]) -> ExitCode {
    // Host flags are accepted in BOTH positions — before the module path (wasmrt's spelling)
    // and immediately after it (wazmrt's). 🔒 `cmem/interop.md` §2.2: a command line must do
    // the same thing under either runtime with only the program name changed, and flag
    // POSITION is part of an argument shape. Everything after the trailing run — or after an
    // explicit `--` — is the guest's argv.
    let (mut flags, rest) = match take_dir_flags(rest, false) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("wasmrt: {e}");
            return ExitCode::FAILURE;
        }
    };
    let Some(path) = rest.first() else {
        eprintln!(
            "wasmrt: usage: wasmrt wasi [--dir <host>[::<guest>]] [--ro-dir …] [--allow-symlink] <file> [flags] [--] [args...]"
        );
        return ExitCode::FAILURE;
    };
    let path = path.clone();
    // The TRAILING run of host flags, immediately after the module path (wazmrt's spelling).
    let guest_argv: Vec<String> = match take_dir_flags(&rest[1..], true) {
        Ok((more, tail)) => {
            flags = flags.merge(more);
            // ⚠️ Scan the tail *including* any `--`, so the marker can stop the scan —
            // stripping it first made `wasmrt wasi m.wasm -- --dir X` complain about a flag the
            // user had explicitly handed to the guest, which is the one case that must stay
            // quiet. Caught by the case-5 probe, not by reading this.
            if let Err(e) = refuse_misplaced_host_flags(tail) {
                eprintln!("wasmrt: {e}");
                return ExitCode::FAILURE;
            }
            // Then drop the marker itself: the guest sees its arguments, not our separator.
            let tail = if tail.first().is_some_and(|a| a == "--") { &tail[1..] } else { tail };
            tail.to_vec()
        }
        Err(e) => {
            eprintln!("wasmrt: {e}");
            return ExitCode::FAILURE;
        }
    };
    let path = path.as_str();
    let loaded = match load_module(path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("wasmrt: {e}");
            return ExitCode::FAILURE;
        }
    };
    run_wasi_loaded(&loaded, &flags, &guest_argv, None)
}

/// Run a loaded WASI command module under `flags`. `decoded` is the module when the caller has already
/// decoded it (the bare path, to choose a mode): decoding it again cost ~1 ms and a second copy of its
/// instructions (efficiency review F4, 2026-11-24).
/// A guest's `proc_exit(n)` as the process status, as wasmtime gives it (owner, 2026-12-04: "I want the
/// proc_exit(256) to align with wasmtime"; contract v49, §2.3 row 1): `n` when it is 0..=125, else an error on stderr
/// and exit 1. WASI preview 1 reserves the statuses from 126 up (126 and 127 are the shell's "cannot execute" and
/// "not found", 128 and above a signal). Until v49 it was `n & 0xff`, so `proc_exit(256)` exited 0: success.
fn exit_status(path: &str, n: i32) -> ExitCode {
    match u8::try_from(n) {
        Ok(s) if s < 126 => ExitCode::from(s),
        _ => {
            // `n` as the guest passed it, an unsigned 32-bit status.
            eprintln!("wasmrt: {path}: exit with invalid exit status outside of [0..126): {}", n as u32);
            ExitCode::FAILURE
        }
    }
}

fn run_wasi_loaded(loaded: &Loaded, flags: &HostFlags, guest_argv: &[String], parsed: Option<module::Parsed<'_>>) -> ExitCode {
    let path = loaded.path.as_str();
    // 🔒 Authorization BEFORE validation, and before anything is decoded here (`interop.md` §3.2).
    if !verify_gate(loaded, &flags.verify) {
        return ExitCode::FAILURE;
    }
    // `--features` narrows the language this module is judged against.
    let features = flags.features.unwrap_or_else(Features::all);
    let Some(md) = load_valid(path, &loaded.bytes, parsed, &features) else {
        return ExitCode::FAILURE;
    };

    // A CSPRNG that cannot be seeded must fail loudly rather than run predictably.
    let Some(ctx) = wasmrt_core::wasi::WasiCtx::new() else {
        eprintln!("wasmrt: no OS entropy available; refusing to run with a predictable RNG");
        return ExitCode::FAILURE;
    };
    // argv[0] is the module path, then whatever follows on our command line.
    let mut ctx = ctx
        .with_args(std::iter::once(path.to_string()).chain(guest_argv.iter().cloned()))
        // ⚠️ ONE call: `WasiCtx::with_env` ASSIGNS rather than appends, so a second call replaces
        // the first (2026-09-19, when the guest still inherited the host and a second call wiped
        // it). Since v35 the guest sees only `--env`, so there is nothing else to layer.
        .with_env(guest_env(&flags.env))
        // A command's stdin is its stdin, as its stdout and stderr already are (letter C56, 4.1.0: it read
        // nothing). wazmrt's CLI and wasmtime give a command its stdin too.
        .inherit_stdin()
        // The guest's fd 1 and fd 2 pass through the CLI's own record of failed output (contract v47, §2.3).
        .with_stdout_writer(Box::new(out::Stream(1)))
        .with_stderr_writer(Box::new(out::Stream(2)));
    // **The guest reaches nothing it was not explicitly granted.** With no `--dir`, every
    // path call returns BADF; there is no implicit cwd preopen.
    for p in &flags.preopens {
        // 🔒 Read-write does NOT include planting symlinks unless `--allow-symlink` asked for it:
        // a workload run has no need to create links, and denying it removes a guest-controlled
        // primitive a second process could later repoint. Following an EXISTING link is unaffected.
        let rights = if p.read_only {
            wasmrt_core::wasi::fs::rights::READ_ONLY
        } else if flags.allow_symlink {
            wasmrt_core::wasi::fs::rights::ALL
        } else {
            wasmrt_core::wasi::fs::rights::READ_WRITE
        };
        if let Err(e) = ctx.preopen_dir(std::path::Path::new(&p.host), &p.guest, rights) {
            eprintln!("wasmrt: cannot preopen {}: errno {e}", p.host);
            return ExitCode::FAILURE;
        }
    }
    let shared = wasmrt_core::wasi::shared(ctx);

    // `--preload` (contract v51): the preloads and the main module in one store, WASI the fallback for both.
    // Without it, the path below is the one every WASI run took before v51.
    if !flags.preloads.is_empty() {
        let inst = match instantiate_with_preloads(md, flags, &features, Some(&shared)) {
            Ok(i) => i,
            // A start function's `proc_exit` (a preload's or the main module's) ends the run with its status.
            Err(_) if shared.borrow().exit_code().is_some() => {
                return exit_status(path, shared.borrow().exit_code().unwrap_or(1));
            }
            Err(PreloadError::Reported) => return ExitCode::FAILURE,
            Err(PreloadError::Message(m)) => {
                eprintln!("wasmrt: {path}: {m}");
                return ExitCode::FAILURE;
            }
        };
        return run_start(inst, path, &shared);
    }

    let imports = match wasmrt_core::wasi::link(&md, &shared) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("wasmrt: {path}: cannot link WASI: {e}");
            return ExitCode::FAILURE;
        }
    };
    let inst = match Instance::new_with(md, imports, flags.limits()) {
        Ok(i) => i,
        // The module's START function runs at instantiation, before `_start`, and a `proc_exit` there ends the
        // run with its status, as one in `_start` does (wazmrt's finding (a), letter C64; wasmtime agrees). It
        // unwinds as a host trap, so the recorded code is consulted first, as below.
        Err(_) if shared.borrow().exit_code().is_some() => {
            return exit_status(path, shared.borrow().exit_code().unwrap_or(1));
        }
        Err(e) => {
            eprintln!("wasmrt: {path}: instantiation failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    run_start(inst, path, &shared)
}

/// Run a WASI command's `_start` and turn how it ended into the process status.
fn run_start(mut inst: Instance, path: &str, shared: &wasmrt_core::wasi::SharedCtx) -> ExitCode {
    let r = inst.invoke("_start", &[]);
    // `proc_exit` unwinds as a host trap, so consult the recorded code before treating the
    // error as a failure — an exit is a normal way for a WASI program to finish.
    let exit = shared.borrow().exit_code();
    let code = if let Some(code) = exit {
        exit_status(path, code)
    } else {
        match r {
            Ok(_) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("wasmrt: {path}: trap: {e}");
                print_backtrace(&inst);
                ExitCode::FAILURE
            }
        }
    };
    // The process ends next: freeing the instance's memory piece by piece cost ~0.4 ms for nothing (efficiency
    // review F5). Its output is already written (stdout is flushed when `main` returns; files are unbuffered).
    core::mem::forget(inst);
    code
}

/// The **bare-path run modes** — `wasmrt <module> …`, the sibling runtime's shape
/// (`interop.md` §2.1, the ADDITIVE target: each runtime accepts the other's spelling and neither
/// loses its own, so a command line written for either drives both).
///
/// | form | what happens |
/// | --- | --- |
/// | `wasmrt m.wasm f 2 3` | calls the export `f` |
/// | `wasmrt prog.wasm [flags] [-- argv]` | runs `_start` as a WASI command, when one is exported |
/// | `wasmrt script.wast` | runs the spec script |
/// | `wasmrt m.wasm` | summarizes + validates, as before |
///
/// ⚠️⚠️ **This changes what the most casual invocation does: a bare path now EXECUTES** a WASI
/// command that previously would only have been summarized. That is a security-posture change, and
/// the rule it was gated on is `cmem/security-model.md` §3b: **the verification gate lands before,
/// or with, this — never after.** It ships in the same commit as `verify_gate` for that reason.
///
/// 🔒 **Z1: a named export that does not exist is a FAILURE**, never a silent fall-back to
/// summarizing (`interop.md` §2.3). Falling back is how `wasmrt m.wasm add 2 3` used to print a
/// summary and exit 0 while ignoring both the export and its arguments — the silent-wrong class.
fn run_bare(args: &[String]) -> ExitCode {
    // Host flags may PRECEDE the path (wasmrt's own position) as well as follow it (wazmrt's).
    let (lead, rest) = match take_dir_flags(args, false) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("wasmrt: {e}");
            return ExitCode::FAILURE;
        }
    };
    let Some(path) = rest.first().cloned() else {
        eprintln!("wasmrt: usage: wasmrt [--features <list>] <file> [<export> args... | wasi-flags [-- argv]]");
        return ExitCode::FAILURE;
    };
    run_bare_path(&path, &rest[1..], lead)
}

fn run_bare_path(path: &str, rest: &[String], lead: HostFlags) -> ExitCode {
    // A `.wast` script, by extension — the sibling dispatches on it and so do we now.
    if std::path::Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("wast"))
    {
        // ⚠️ The flags parsed BEFORE the path are carried through. Rebuilding an argv and
        // re-parsing dropped them, so `wasmrt --verify enforce s.wast` ran the script — the same
        // flag as a subcommand (`wasmrt wast --verify enforce s.wast`) refused it.
        return match collect_wast_args(rest) {
            Ok((mut files, verbose, trailing)) => {
                let p = std::path::Path::new(path);
                if p.is_dir() {
                    collect_wast(p, &mut files);
                } else {
                    files.insert(0, p.to_path_buf());
                }
                run_wast_files(files, verbose, &lead.merge(trailing))
            }
            Err(e) => {
                eprintln!("wasmrt: {e}");
                ExitCode::FAILURE
            }
        };
    }
    // The trailing run of host flags — wazmrt's position. A single-dash token here is the guest's
    // (§2.4a), and everything from the first non-flag on is the export name or the guest's argv.
    let (trailing, tail) = match take_dir_flags(rest, true) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("wasmrt: {e}");
            return ExitCode::FAILURE;
        }
    };
    let flags = lead.merge(trailing);
    if let Err(e) = refuse_misplaced_host_flags(tail) {
        eprintln!("wasmrt: {e}");
        return ExitCode::FAILURE;
    }
    // 🔒 An explicit `--` means "everything after this is the GUEST's", and that has to be
    // remembered: without this flag the first word was still matched against the export names, so
    // `wasmrt prog.wasm -- status` CALLED the export `status` instead of running `_start` with
    // argv `["status"]`. The marker is the user saying which mode they want; second-guessing it
    // makes `--` decorative (§2.4a).
    let guest_argv_forced = tail.first().is_some_and(|a| a == "--");
    let tail: Vec<String> = if guest_argv_forced {
        tail[1..].to_vec()
    } else {
        tail.to_vec()
    };

    let loaded = match load_module(path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("wasmrt: {e}");
            return ExitCode::FAILURE;
        }
    };
    // Its structure read here only to ask WHICH MODE this is — the module's exports decide; its bodies
    // are read when it is validated. The gate still runs before validation, and before anything
    // executes; a summarize that never executes is never gated at all (§3.2).
    let md = match module::parse(&loaded.bytes) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("wasmrt: {path}: decode failed{}: {e}", at_offset());
            return ExitCode::FAILURE;
        }
    };
    let exports_func = |n: &str| {
        md.module()
            .exports
            .iter()
            .any(|e| e.name == n && matches!(e.ty, Extern::Func(_)))
    };
    let has_start = exports_func("_start");
    let first_is_export = tail.first().is_some_and(|f| exports_func(f));

    match tail.first() {
        // A word follows the path: an export name, or — when the module is a WASI command — the
        // guest's own argv (`prog.wasm install --yes`).
        // An export name only when the user did NOT mark the rest as the guest's.
        Some(first) if !guest_argv_forced && first_is_export => {
            call_export(&loaded, &flags, first, &tail[1..], Some(md))
        }
        Some(_) if has_start => run_wasi_loaded(&loaded, &flags, &tail, Some(md)),
        // `--` was given, so these are guest arguments — but there is no `_start` to give them to.
        Some(_) if guest_argv_forced => {
            eprintln!(
                "wasmrt: {path} exports no `_start`, so the arguments after `--` have nowhere to go"
            );
            ExitCode::FAILURE
        }
        Some(first) => {
            eprintln!(
                "wasmrt: no exported function `{first}` in {path} (and it exports no `_start`)"
            );
            ExitCode::FAILURE
        }
        None if has_start => run_wasi_loaded(&loaded, &flags, &[], Some(md)),
        // Nothing to execute: inspect it, exactly as before, and do not gate.
        None => summarize_loaded(&loaded, md, &flags),
    }
}

/// Read a module file, **assembling it first when it is `.wat` text**.
///
/// `wasmrt run prog.wat` used to fail with *"not a WebAssembly binary (bad magic)"* — the assembler
/// was right there in the same binary, but only reachable as a separate `wasmrt wat` step. The oracle
/// accepted `.wat` on its run path all along, so this was a port/oracle divergence of exactly the
/// shape today keeps producing: a capability present in one and absent in the other, with nothing
/// comparing them.
///
/// **One helper, used by every path that loads a module** (`run`, `wasi`, summarize) rather than three
/// copies of the sniff — the same reasoning as wazmrt hanging its validation guard off the existing
/// `will_execute` predicate. A fourth loader added later inherits this instead of having to remember.
///
/// Dispatch is on the **extension**, matching the oracle: predictable, and it keeps a malformed
/// *binary* reporting a decode error rather than being fed to the assembler and blamed for bad syntax.
///
/// ⚠️ What executes is the **assembled bytes**, not the file on disk. That matters for anything that
/// hashes what it runs: [`load_module`] pins the assembled module, the in-memory bytes, never a
/// re-read of the path.
fn read_module_bytes(path: &str) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    if std::path::Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("wat"))
    {
        return wasmrt_core::wat::assemble(&bytes)
            .map_err(|e| format!("{path}: cannot assemble: {e}"));
    }
    Ok(bytes)
}

/// Format an invalid-module report, **shaped to match wasmtime**.
///
/// wasmtime 47 on `(func (result i32) i64.const 1)`:
///
/// ```text
/// Invalid input WebAssembly code at offset 33: type mismatch: expected i32, found i64
/// ```
///
/// So: the byte offset **in decimal**, from the start of the module — the same origin wasmtime uses,
/// so the two tools' numbers are directly comparable on the same file — then the two types. The
/// function index is ours to add: wasmtime does not print it, and it is what makes a twenty-body
/// module tractable. Anything the validator did not record is simply omitted rather than guessed.
/// `" at offset N"` for the last decode failure, or nothing when none was recorded (3.0.0: wasmtime
/// gives every malformed module a byte offset, and so does wasmrt now — review I1, sibling C).
fn at_offset() -> String {
    wasmrt_core::module::last_decode_offset().map_or_else(String::new, |off| format!(" at offset {off}"))
}

fn invalidity_report(e: &ValidateError) -> String {
    let site = wasmrt_core::validate::last_failure_site();
    let mut s = String::from("invalid module");
    if let Some(off) = site.offset {
        s.push_str(&format!(" at offset {off}"));
    }
    if let Some(i) = site.func_index {
        s.push_str(&format!(" (function {i})"));
    }
    // wasmtime's words where the validator knows them (3.0.0: wasmparser's, which wasmtime prints).
    if let Some(words) = wasmrt_core::validate::last_failure_message() {
        s.push_str(": ");
        s.push_str(&words);
        return s;
    }
    match (site.expected, site.found) {
        (Some(exp), Some(found)) => s.push_str(&format!(": type mismatch: expected {exp:?}, found {found:?}")),
        // `ValidateError`'s Display already leads with "invalid module: "; say it once.
        _ => {
            let msg = e.to_string();
            s.push_str(": ");
            s.push_str(msg.strip_prefix("invalid module: ").unwrap_or(&msg));
        }
    }
    s
}

/// Print the trap's call stack, innermost first, to **stderr**.
///
/// Stderr deliberately, like the trap line itself: `wasmrt wasi prog.wasm > out.txt` must capture
/// only the guest's output, not our diagnostics — the oracle mixes them into stdout and that is a
/// divergence we keep.
///
/// `+N` is the byte offset from the start of the module, which is what `wasm-objdump` prints.
fn print_backtrace(inst: &interp::Instance) {
    let frames = inst.backtrace();
    if frames.is_empty() {
        return;
    }
    let mut unnamed = false;
    for (i, f) in frames.iter().enumerate() {
        let lead = if i == 0 { "at" } else { "by" };
        match inst.frame_name(f).and_then(|n| core::str::from_utf8(n).ok()) {
            Some(name) => eprintln!("  {lead} {name} (fn[{}]) +{:#x}", f.func_index, f.offset),
            None => {
                unnamed = true;
                eprintln!("  {lead} fn[{}] +{:#x}", f.func_index, f.offset);
            }
        }
    }
    if unnamed {
        eprintln!("  (no name section: rebuild the guest unstripped for symbols)");
    }
}

/// `wasmrt wat <file.wat> [-o out.wasm]` — assemble text to a binary.
fn assemble_wat(rest: &[String]) -> ExitCode {
    // §2.4a: `wat` has no guest argv, so EVERY argument is in a host-flag position.
    let mut i = 0;
    while i < rest.len() {
        if rest[i] == "-o" {
            i += 2;
            continue;
        }
        if is_flag(&rest[i]) {
            return unknown_flag(&rest[i], false);
        }
        i += 1;
    }
    let Some(path) = rest.first() else {
        eprintln!("wasmrt: usage: wasmrt wat <file.wat> [-o <out.wasm>]");
        return ExitCode::FAILURE;
    };
    let src = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("wasmrt: cannot read {path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let bytes = match wasmrt_core::wat::assemble(&src) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("wasmrt: {path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let out = rest
        .iter()
        .position(|a| a == "-o")
        .and_then(|i| rest.get(i + 1));
    match out {
        Some(o) => {
            // Never the input itself: `wat x.wat -o x.wat` replaced the source with the binary (review H3).
            let same = std::fs::canonicalize(o).ok().is_some_and(|out| std::fs::canonicalize(path).ok() == Some(out));
            if same {
                eprintln!("wasmrt: refusing to write the output over the input {path}");
                return ExitCode::FAILURE;
            }
            if let Err(e) = write_replacing(std::path::Path::new(o), &bytes, "") {
                eprintln!("wasmrt: cannot write {o}: {e}");
                return ExitCode::FAILURE;
            }
            println!("{o}: {} bytes", bytes.len());
        }
        None => println!("{path}: assembled {} bytes", bytes.len()),
    }
    ExitCode::SUCCESS
}

/// Write `bytes` to `path` whole or not at all: into a temporary file beside it, then renamed over it, so an
/// interrupted or failed run leaves the old file intact (review H2 / H3, 2026-11-24).
fn write_replacing(path: &std::path::Path, bytes: &[u8], tag: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    // A path that exists and is not a regular file — a device such as `NUL` or `/dev/null` — is written in place:
    // renaming over it fails on Windows and would replace a device node on Unix (re-review N1, 2026-11-24).
    // Only a regular file, or a path that does not exist yet, is replaced via a temporary file; `NUL` on Windows
    // answers no metadata at all, so "not known to be a regular file or absent" is what writes in place.
    let replaceable = match std::fs::metadata(path) {
        Ok(m) => m.is_file(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    };
    if !replaceable {
        return std::fs::write(path, bytes);
    }
    // A symlink is written THROUGH: its file is the one replaced, and the link stays (a rename over the link
    // replaced the link itself); a dangling one is refused. A read-only file is refused, on every OS — a rename on
    // Unix ignores the file's own permission bits, where Windows refuses (re-review notes, 2026-11-24).
    let real = resolve_link(path)?;
    let path = real.as_path();
    let old = std::fs::metadata(path).ok();
    // Not on WASI: preview 1 reports no permission bits, so std calls EVERY file read-only there (`readonly()` is
    // `mode & 0o222 == 0`); the host's own rename refuses what it must.
    #[cfg(not(target_os = "wasi"))]
    if old.as_ref().is_some_and(|m| m.permissions().readonly()) {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "the file is read-only"));
    }
    // The file is REPLACED, so it is never seen half-written: a hard link elsewhere keeps the old contents (the
    // README says so). A short name of its own beside the target — `.wasmrt-tmp-<tag><pid>-<n>` — not the target's
    // name plus a suffix, which could pass the file-name length limit.
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    // Created NEW, so a file or link already at that name is never written through (security re-review note); one
    // there already — left by a killed run that had this process id — moves on to the next name rather than failing
    // (re-review, 2026-11-24). On Unix, replacing a file, it is private (0600) until `prepare_temp` gives it the old
    // file's mode; making a NEW file, it is created 0666 and the umask applies, as to any new file — renamed into
    // place with no old mode to copy, a 0600 temp made every new output and pin DB private (release review R1).
    #[cfg(unix)]
    let new_mode: u32 = if old.is_some() { 0o600 } else { 0o666 };
    let mut tries = 0;
    let (tmp, mut f) = loop {
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = dir.join(format!("{TEMP_PREFIX}{tag}{}-{n}", run_tag()));
        let mut open = std::fs::OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, new_mode);
        match open.open(&tmp) {
            Ok(f) => break (tmp, f),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && tries < 64 => tries += 1,
            Err(e) => return Err(e),
        }
    };
    let written = f.write_all(bytes).and_then(|()| f.sync_all());
    drop(f);
    match written.and_then(|()| prepare_temp(&tmp, old.as_ref())) {
        Ok(Ready::Rename) => std::fs::rename(&tmp, path).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp); // ours: this run created it
        }),
        #[cfg(unix)]
        Ok(Ready::InPlace) => {
            let _ = std::fs::remove_file(&tmp);
            match &old {
                Some(m) => write_in_place(path, m, bytes),
                None => Err(std::io::Error::other("the file vanished while it was being written")),
            }
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// How `write_replacing` puts its temporary file in place.
enum Ready {
    /// Renamed over the target.
    Rename,
    /// The target's owner cannot be given to the temporary file (Unix, not permitted): the target is written in place
    /// instead, keeping its owner, at the cost of atomicity.
    #[cfg(unix)]
    InPlace,
}

/// Give the temporary file the old file's owner (Unix) and then its permissions — in that order, because a `chown`
/// clears the setuid and setgid bits (re-review N3, 2026-11-24). The owner is changed only where it differs, so a
/// user replacing their own file never needs a permission they lack.
fn prepare_temp(tmp: &std::path::Path, old: Option<&std::fs::Metadata>) -> std::io::Result<Ready> {
    let Some(old) = old else { return Ok(Ready::Rename) };
    #[cfg(target_os = "wasi")]
    let _ = (tmp, old); // nothing to carry over: see below
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let new = std::fs::metadata(tmp)?;
        if (new.uid(), new.gid()) != (old.uid(), old.gid())
            && std::os::unix::fs::chown(tmp, Some(old.uid()), Some(old.gid())).is_err()
        {
            return Ok(Ready::InPlace);
        }
    }
    // Not on WASI: preview 1 has no permission bits to copy, and std's `set_permissions` is ENOSYS there.
    #[cfg(not(target_os = "wasi"))]
    std::fs::set_permissions(tmp, old.permissions())?;
    Ok(Ready::Rename)
}

/// Write `bytes` over the file `old` describes, in place. It is opened without truncating and checked to be that
/// same file (device and inode) before anything is changed: a name swapped for another file or a link between the
/// check and the open is refused, not written through (security re-review, 2026-11-24).
#[cfg(unix)]
fn write_in_place(path: &std::path::Path, old: &std::fs::Metadata, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::MetadataExt as _;
    let mut f = std::fs::OpenOptions::new().write(true).open(path)?;
    let now = f.metadata()?;
    if (now.dev(), now.ino()) != (old.dev(), old.ino()) {
        return Err(std::io::Error::other("the file was replaced while it was being written"));
    }
    f.set_len(0)?;
    f.write_all(bytes)?;
    f.sync_all()
}

/// The temporary files `write_replacing` makes beside a target.
const TEMP_PREFIX: &str = ".wasmrt-tmp-";

/// This run's number in its temporary files' names: the process id. WASI has no process ids — std's
/// `process::id` panics on wasip1 ("no pids on this platform") — so there it is a random number from the host
/// (`RandomState`'s keys come from WASI's `random_get`). The name is created NEW either way, so a clash only
/// moves on to the next name.
fn run_tag() -> u64 {
    #[cfg(not(target_os = "wasi"))]
    {
        u64::from(std::process::id())
    }
    #[cfg(target_os = "wasi")]
    {
        use std::hash::{BuildHasher as _, Hasher as _};
        std::hash::RandomState::new().build_hasher().finish()
    }
}

/// `path` itself, or — when it is a symlink — the file it names. A symlink to nothing is refused: following it
/// would create a file wherever it points (security re-review, 2026-11-24).
fn resolve_link(p: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    if !std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()) {
        return Ok(p.to_path_buf());
    }
    std::fs::canonicalize(p).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => std::io::Error::new(e.kind(), "it is a symlink to a file that does not exist"),
        _ => e,
    })
}

/// The tag in the name of a pin DB's temporary files: `pin-` and a hash of the DB's file name. Only the run holding
/// that DB's `PinLock` writes one, so under the lock any file with the tag was left by a run that died.
fn pin_temp_tag(db: &std::path::Path) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325; // FNV-1a, 64-bit
    for b in db.file_name().unwrap_or_default().as_encoded_bytes() {
        h = (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("pin-{h:016x}-")
}

/// Remove the temporary files a killed run left beside the pin DB `db` — those with its `pin_temp_tag`. Run under
/// `PinLock`; another target's temporary files, which may be mid-write, are not touched (re-review N5).
fn remove_dead_temps(db: &std::path::Path) {
    let dir = db.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    let ours = format!("{TEMP_PREFIX}{}", pin_temp_tag(db));
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            if e.file_name().to_str().is_some_and(|n| n.starts_with(&ours)) && e.file_type().is_ok_and(|t| t.is_file()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// An exclusive lock on a pin DB for one read-modify-write: the operating system's lock on `<db>.lock`, which is
/// released when the file is closed — when this is dropped, or when the process dies — so a killed run leaves no
/// lock to guess about (re-review N1, 2026-11-24). Concurrent `wasmrt pin` runs each read the DB, added their lines
/// and wrote it, and one run's pins could vanish while every run exited 0. The file itself stays beside the DB:
/// removing it would let two runs lock two different files of that name.
struct PinLock {
    _file: std::fs::File,
}

impl PinLock {
    /// Wait up to ten seconds for the lock, then refuse rather than hang. A filesystem without file locks (some
    /// network mounts) is refused with its error.
    fn acquire(db: &std::path::Path) -> Result<PinLock, String> {
        let mut lock = db.as_os_str().to_owned();
        lock.push(".lock");
        let lock = std::path::PathBuf::from(lock);
        // A symlink at the lock's name is refused: opening it would create a file wherever it points (security
        // re-review, 2026-11-24).
        if std::fs::symlink_metadata(&lock).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(format!("cannot lock pin DB {db:?}: {lock:?} is a symlink"));
        }
        // A lock file another user created may not be writable by this one: a read-only handle locks as well.
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock)
            .or_else(|e| match e.kind() {
                std::io::ErrorKind::PermissionDenied => std::fs::File::open(&lock),
                _ => Err(e),
            })
            .map_err(|e| format!("cannot lock pin DB {db:?}: {e}"))?;
        // …and the file opened is the one at that name, not a link swapped in after the check.
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let opened = file.metadata().map(|m| (m.dev(), m.ino())).ok();
            let named = std::fs::symlink_metadata(&lock).map(|m| (m.dev(), m.ino())).ok();
            if opened.is_none() || opened != named {
                return Err(format!("cannot lock pin DB {db:?}: {lock:?} changed while it was opened"));
            }
        }
        for _ in 0..500 {
            match file.try_lock() {
                Ok(()) => return Ok(PinLock { _file: file }),
                Err(std::fs::TryLockError::WouldBlock) => std::thread::sleep(std::time::Duration::from_millis(20)),
                Err(std::fs::TryLockError::Error(e)) => return Err(format!("cannot lock pin DB {db:?}: {e}")),
            }
        }
        Err(format!("pin DB {db:?} is locked by another run"))
    }
}

/// `wasmrt wast <file.wast | dir>...` — run spec scripts and report the pass profile.
fn run_wast(rest: &[String]) -> ExitCode {
    if rest.is_empty() {
        eprintln!("wasmrt: usage: wasmrt wast <file.wast | directory>...");
        return ExitCode::FAILURE;
    }
    match collect_wast_args(rest) {
        Ok((files, verbose, flags)) => run_wast_files(files, verbose, &flags),
        Err(e) => {
            eprintln!("wasmrt: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Split `wast` arguments into scripts, `-v`, and host flags.
///
/// ⚠️⚠️ **Flags are honoured WHEREVER they appear, because `wast` has no guest argv.** This used to
/// parse one leading run for the flags and then scan separately for the files, so
/// `wasmrt wast s.wast --verify enforce` **accepted the flag and dropped it** — the script ran
/// unverified while the same flag before the path refused it. A security flag that is silently
/// ignored is worse than one that is rejected. The single pass also retires the hand-kept list of
/// value-taking flags that the file scan needed, and which had already mistaken a flag's VALUE for
/// a script path once.
fn collect_wast_args(
    rest: &[String],
) -> Result<(Vec<std::path::PathBuf>, bool, HostFlags), String> {
    let mut flags = HostFlags::default();
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    let mut verbose = false;
    let mut args = rest;
    loop {
        // `-v` is `wast`'s own flag and is not a host flag, so it is taken out first — otherwise
        // the host-flag parser would stop at it and the rest of the line would be read as files.
        while args.first().is_some_and(|a| a == "-v") {
            verbose = true;
            args = &args[1..];
        }
        let (run, tail) = take_dir_flags(args, false)?;
        flags = flags.merge(run);
        match tail.first() {
            None => break,
            // `--` ends host flags for a guest; `wast` has no guest, so it means nothing here and
            // saying so is better than reading it as a filename.
            Some(a) if a == "--" => return Err(String::from("`--` has no meaning for `wast`")),
            Some(a) if a == "-v" => {
                verbose = true;
                args = &tail[1..];
            }
            Some(a) => {
                let path = std::path::Path::new(a);
                if path.is_dir() {
                    collect_wast(path, &mut files);
                } else {
                    files.push(path.to_path_buf());
                }
                args = &tail[1..];
            }
        }
    }
    files.sort();
    Ok((files, verbose, flags))
}

/// Run the scripts. Separate from the parsing so the **bare-path form** (`wasmrt script.wast`) can
/// hand over the flags it already parsed — it used to rebuild an argv and re-parse, which silently
/// **dropped every flag before the path**: `wasmrt --verify enforce s.wast` ran the script.
fn run_wast_files(
    files: Vec<std::path::PathBuf>,
    verbose: bool,
    gate_flags: &HostFlags,
) -> ExitCode {

    let (mut passed, mut failed, mut skipped, mut errored) = (0usize, 0usize, 0usize, 0usize);
    let mut worst: Vec<(String, usize)> = Vec::new();
    // Corpus-wide skip census, keyed by the reason with its variable tail stripped. A skip
    // total nobody can attribute is a number, not a measurement — this is what makes the
    // remaining skip work scopeable.
    let mut skip_census: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for f in &files {
        let loaded = match load_script(&f.to_string_lossy()) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("wasmrt: {e}");
                errored += 1;
                continue;
            }
        };
        // 🔒 Gated like every other execute path: a script runs the modules it carries.
        if !verify_gate(&loaded, &gate_flags.verify) {
            errored += 1;
            continue;
        }
        let src = loaded.bytes;
        // ⚠️⚠️ The **path**, not the basename. Seven basenames occur twice in the spec corpus
        // — `binary`, `br_on_cast`, `br_on_cast_fail`, `exports`, `imports`, `memory`, `throw`
        // — once at the top level and once under `proposals/`. Printing only the basename made
        // two different files indistinguishable in the report, and any analysis keyed on that
        // name silently merged them: a regression in one could be netted out by a gain in the
        // other and the per-file "no file lost a pass" check would report NONE.
        //
        // 🎓 **A gate whose identifier is not unique is not a gate.** Found 2026-08-19 when the
        // same file read 1 failure standalone and 12 in the corpus walk — which looked like a
        // harness state leak and was two files wearing one name.
        let name = f
            .strip_prefix(std::env::current_dir().unwrap_or_default())
            .unwrap_or(f)
            .to_string_lossy();
        // Each file under the features it is written against (`features_for_script`): a proposal can
        // change what is valid, so a core file must not run with one it does not expect. The
        // features are judged on the file's ABSOLUTE path, not the cwd-relative `name` printed
        // above: run from inside the suite folder, `proposals/threads/imports.wast` has no
        // `testsuite` in it and got every feature (review I2, 2026-11-23).
        let absolute = std::fs::canonicalize(f).unwrap_or_else(|_| f.to_path_buf());
        let features = wasmrt_core::wast::features_for_script(&absolute.to_string_lossy());
        match wasmrt_core::wast::run_script_with(&src, features, gate_flags.limits()) {
            Ok(s) => {
                passed += s.passed;
                failed += s.failed;
                skipped += s.skipped;
                if s.failed > 0 {
                    worst.push((name.to_string(), s.failed));
                }
                // ⚠⚠ Report a file that only SKIPS, too. Listing on `failed > 0` alone made
                // every skips-only file invisible — so the skip total could be read but never
                // ATTRIBUTED, and scoping the remaining skip work from this report was
                // impossible: 234 of 1,024 skips lived in files that printed nothing.
                // A report that cannot account for a number it prints is not a report.
                for r in &s.skips {
                    // Group on the reason's stable head: everything before the parenthesised
                    // detail, which carries file-specific text (a type index, a name) and
                    // would otherwise make every skip its own category.
                    let key = r.split_once(" (").map_or(r.as_str(), |(h, _)| h).to_string();
                    *skip_census.entry(key).or_default() += 1;
                }
                // ⚠️⚠️ **EVERY file prints a row, including a clean one.** The condition here
                // was `verbose || s.failed > 0 || s.skipped > 0`, and that left the per-file gate
                // (`scripts/conformance-diff.ts`) structurally blind in one direction: a clean
                // file is absent from the baseline, so it has no recorded pass count, so passes
                // it later loses to SKIPS cannot be detected. The gate's own header records two
                // earlier holes of this family; this is the third, and X1 landed in it —
                // `custom-page-sizes/memory_max.wast` went 2 passed -> 0 passed / 6 skipped and
                // the gate printed "no file lost a pass".
                //
                // 🎓 The rule the project already had: *a gate that cannot fail is decoration.*
                // Here it could fail, but only for files that were already failing. 288 rows is
                // a cheap price for a join with no missing side.
                {
                    println!("{name}: {s}");
                    if verbose {
                        // All recorded failures, not a sample: triaging a file means seeing
                        // the distinct reasons, and three of forty-six is not a diagnosis.
                        for m in &s.failures {
                            println!("    {m}");
                        }
                        for m in &s.skips {
                            println!("    SKIP {m}");
                        }
                    }
                }
            }
            Err(e) => {
                // The file did not even parse — a runner-level problem, kept separate from
                // assertion failures so it cannot hide in the totals.
                errored += 1;
                println!("{name}: PARSE ERROR: {e}");
            }
        }
    }

    worst.sort_by_key(|(_, c)| core::cmp::Reverse(*c));
    println!("\n=== conformance summary ===");
    println!("files      {} ({errored} unparseable)", files.len());
    println!("passed     {passed}");
    println!("failed     {failed}");
    println!("skipped    {skipped}  (constructs this build cannot put to the test)");
    let adjudicated = passed + failed;
    if adjudicated > 0 {
        let pct = (passed as f64) * 100.0 / (adjudicated as f64);
        println!("pass rate  {pct:.1}% of {adjudicated} adjudicated assertions");
    }
    if !worst.is_empty() {
        println!("\nworst files:");
        for (n, c) in worst.iter().take(15) {
            println!("  {c:>6}  {n}");
        }
    }
    if !skip_census.is_empty() {
        let mut rows: Vec<(&String, &usize)> = skip_census.iter().collect();
        rows.sort_by_key(|(n, c)| (core::cmp::Reverse(**c), (*n).clone()));
        println!("\nskip reasons:");
        for (n, c) in rows.iter().take(20) {
            println!("  {c:>6}  {n}");
        }
    }
    // ⚠️⚠️ A test runner's exit status must say whether the tests passed. This was
    // unconditionally SUCCESS — a failed assertion, an unparseable script and an unreadable file
    // all exited 0 — so no CI job could gate on `wasmrt wast`. wazmrt and `wasmtime wast` both
    // exit non-zero (measured 2026-09-19). SKIPS do not fail the run: they are reported
    // separately, and the per-file gate (`scripts/conformance-diff.ts`) is what judges them.
    if failed > 0 || errored > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn collect_wast(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_wast(&p, out);
        } else if p.extension().is_some_and(|x| x == "wast") {
            out.push(p);
        }
    }
}

fn print_help() {
    println!(
        "wasmrt {} — a fast, small WebAssembly runtime\n\n\
         USAGE — both spellings work, so a command line written for either runtime runs here:\n    \
         wasmrt <module> <export> [args...]      call an exported function\n    \
         wasmrt <module> [wasi-flags] [-- argv]  run a WASI `_start` command\n    \
         wasmrt <module>                         summarize + type-check (executes nothing)\n    \
         wasmrt <script.wast>                    run a .wast spec script\n    \
         wasmrt run <file> <fn> [args...]        call an exported function\n    \
         wasmrt wasi [flags] <file> [-- argv]    run a WASI preview-1 program (_start)\n    \
         wasmrt wat <file.wat> [-o out.wasm]     assemble the text format to a binary\n    \
         wasmrt wast <file|dir>... [-v]          run .wast spec scripts\n    \
         wasmrt pin <file|dir> [--db <path>]     print (and record) pin digests\n    \
         wasmrt -h | --help                      show this help\n    \
         wasmrt -v | --version                   show the version\n\n\
         LANGUAGE (must come BEFORE the module path — it selects what is accepted, and\n\
         after the path it would already be too late, so it is an error there):\n    \
           --features <list>           e.g. `wasm2`, `all,-simd`, `gc` — comma-separated; bare\n                                \
           names start from nothing, a signed item from `all`.\n                                \
           Presets: wasm1 wasm2 wasm3 all, and mvp lime1 -all.\n                                \
           Names are binaryang's (D2); wasm-tools-only names warn\n\n\
         WASI — a guest reaches ONLY what you preopen:\n    \
           --dir <host>[:<guest>]      grant read-write access to a directory (`::` also\n                                \
           accepted). <host> is `./rel`, `../rel`, `.` or an\n                                \
           absolute path (`C:/p` on Windows): a bare `data` is\n                                \
           an error — write `./data`\n    \
           --ro-dir <host>[:<guest>]   grant read-only access (propagates to the subtree)\n    \
           --allow-symlink             let the guest CREATE symlinks (off by default)\n    \
           --env KEY=VALUE             set one variable for the guest (repeatable; the guest\n                                \
           sees ONLY these, none of the host's; a repeated KEY\n                                \
           replaces the earlier one)\n    \
           --max-memory <size>         byte budget for the memories and tables together,\n                                \
           8 bytes a table entry (e.g. 512M, 2G); also the\n                                \
           bytes held by frames waiting on calls\n    \
           --max-table-elems <count>   table-entry ceiling\n    \
           --max-gc-bytes <size>       bytes of GC objects EVER made (8 per object + their\n                                \
           fields' declared widths, as stored; none is freed:\n                                \
           there is no collector)\n    \
           --max-iterations <count>    stop a guest that never returns (default 1G, 0 = off;\n                                \
           one iteration = one loop back-edge or one tail call)\n\n\
         With no --dir, every path call returns BADF — there is no implicit cwd.\n\n\
         LINKING:\n    \
           --preload NAME=PATH         instantiate PATH first; the module imports its exports\n                                \
           from NAME (repeatable, in order; each is pinned and\n                                \
           validated like the module itself)\n\n\
         VERIFICATION — off unless a pin DB is installed:\n    \
           --pins <path>               use this pin DB instead of the default\n    \
           --verify off|warn|enforce   raise strictness (it can never be lowered)\n    \
           --no-verify, --yes          run an unpinned module anyway (refused under enforce)\n\n\
         <file> is a `.wasm` binary or `.wat` text; text is assembled first, then validated\n\
         and run exactly like a binary.\n\n\
         An unrecognised flag is an error (`unknown flag`, exit 1). After the module path a\n\
         single-dash argument is the GUEST's (wasmrt prog.wasm -la); use `--` to hand it\n\
         a `--flag` of its own: wasmrt prog.wasm -- --help\n\n\
         A host flag written AFTER the guest's first argument would never apply, so it is an\n\
         error (`prog.wasm install --yes`, exit 1); write `prog.wasm install -- --yes` to give\n\
         the guest its own --yes.",
        wasmrt_core::VERSION
    );
}

fn run_export(rest: &[String]) -> ExitCode {
    // The leading run of host flags — a preopen is meaningless here because a bare export call wires no
    // WASI, but the verification, ceiling, language and `--preload` flags all apply.
    let (flags, rest) = match take_dir_flags(rest, false) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("wasmrt: {e}");
            return ExitCode::FAILURE;
        }
    };
    // §2.4a: a flag where the path or the function name goes is unknown. The function's ARGUMENTS
    // are not checked — `-1` is a value there.
    if let Some(f) = rest.iter().take(2).find(|a| is_flag(a)) {
        return unknown_flag(f, false);
    }
    let (path, func) = match (rest.first(), rest.get(1)) {
        (Some(p), Some(f)) => (p.as_str(), f.as_str()),
        _ => {
            eprintln!("wasmrt: usage: wasmrt run [--features <list>] <file> <function> [args...]");
            return ExitCode::FAILURE;
        }
    };
    let loaded = match load_module(path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("wasmrt: {e}");
            return ExitCode::FAILURE;
        }
    };
    call_export(&loaded, &flags, func, &rest[2..], None)
}

/// Call `func` on a loaded module. Shared by `wasmrt run` and the bare-path form, which hands in the
/// module it already decoded (`decoded`; efficiency review F4).
fn call_export(loaded: &Loaded, flags: &HostFlags, func: &str, args: &[String], parsed: Option<module::Parsed<'_>>) -> ExitCode {
    let path = loaded.path.as_str();
    // 🔒 Authorization first (`interop.md` §3.2).
    if !verify_gate(loaded, &flags.verify) {
        return ExitCode::FAILURE;
    }
    // §4.5.1: instantiation is defined only for a **valid** module, so nothing executes before
    // validation. This path used to skip it — `wasmrt run` would happily execute an ill-typed
    // module and print a plausible answer, while `wasmrt wasi` next door refused the same bytes.
    // An asymmetry between two entry points of one binary is a bug, not a style difference.
    //
    // ⚠️ …and the SAME asymmetry came back in the other dimension: this validated with
    // `Features::all()` while `wasmrt wasi` used `flags.features`, so `--features mvp` was
    // accepted here and silently dropped — measured, a SIMD module ran under `mvp` and printed
    // its answer. **Every path that judges a module judges it under the configured language.**
    let features = flags.features.unwrap_or_else(Features::all);
    let Some(module) = load_valid(path, &loaded.bytes, parsed, &features) else {
        return ExitCode::FAILURE;
    };
    // Resolve the export's signature so args/results can be typed.
    let Some(sig) = module.exports.iter().find_map(|e| match &e.ty {
        Extern::Func(ft) if e.name == func => Some((e.index, ft.clone())),
        _ => None,
    }) else {
        eprintln!("wasmrt: no exported function `{func}` in {path}");
        return ExitCode::FAILURE;
    };
    let (index, ft) = sig;

    let arg_strs = args;
    if arg_strs.len() != ft.params.len() {
        eprintln!(
            "wasmrt: `{func}` takes {} argument(s), got {}",
            ft.params.len(),
            arg_strs.len()
        );
        return ExitCode::FAILURE;
    }
    let mut args: Vec<Value> = Vec::with_capacity(arg_strs.len());
    for (s, &pt) in arg_strs.iter().zip(&ft.params) {
        match parse_arg(s, pt) {
            Ok(v) => args.push(v),
            Err(()) => {
                eprintln!("wasmrt: cannot parse `{s}` as {}", type_name(pt));
                return ExitCode::FAILURE;
            }
        }
    }

    // The ceilings apply to a plain export call too — an unbounded loop is unbounded whichever
    // entry point reached it.
    // `--preload` (contract v51): the main module imports from the preloads, and nothing else is offered.
    let built = if flags.preloads.is_empty() {
        Instance::new_with(module, wasmrt_core::interp::Imports::new(), flags.limits())
            .map_err(|e| PreloadError::Message(e.to_string()))
    } else {
        instantiate_with_preloads(module, flags, &features, None)
    };
    let mut inst = match built {
        Ok(i) => i,
        Err(PreloadError::Reported) => return ExitCode::FAILURE,
        Err(PreloadError::Message(e)) => {
            eprintln!("wasmrt: cannot instantiate {path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let code = match inst.invoke_index(index, &args) {
        Ok(results) => {
            let printed: Vec<String> = results
                .iter()
                .zip(&ft.results)
                .map(|(&v, &rt)| format_result(v, rt))
                .collect();
            println!("{}", printed.join(" "));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("wasmrt: trap: {e}");
            print_backtrace(&inst);
            ExitCode::FAILURE
        }
    };
    // The process ends next: skip freeing the instance piece by piece (efficiency review F5).
    core::mem::forget(inst);
    code
}

fn parse_arg(s: &str, ty: ValType) -> Result<Value, ()> {
    match ty {
        ValType::I32 => s.parse::<i32>().map(interp::i32_value).map_err(|_| ()),
        ValType::I64 => s.parse::<i64>().map(interp::i64_value).map_err(|_| ()),
        ValType::F32 => s.parse::<f32>().map(interp::f32_value).map_err(|_| ()),
        ValType::F64 => s.parse::<f64>().map(interp::f64_value).map_err(|_| ()),
        _ => Err(()),
    }
}

fn format_result(v: Value, ty: ValType) -> String {
    match ty {
        ValType::I32 => interp::as_i32(v).to_string(),
        ValType::I64 => interp::as_i64(v).to_string(),
        ValType::F32 => interp::as_f32(v).to_string(),
        ValType::F64 => interp::as_f64(v).to_string(),
        _ => format!("0x{v:x}"),
    }
}

fn type_name(ty: ValType) -> &'static str {
    match ty {
        ValType::I32 => "i32",
        ValType::I64 => "i64",
        ValType::F32 => "f32",
        ValType::F64 => "f64",
        _ => "a non-numeric type",
    }
}

/// Summarize an already-loaded, already-decoded module — the bare-path form has both in hand.
fn summarize_loaded(loaded: &Loaded, parsed: module::Parsed<'_>, flags: &HostFlags) -> ExitCode {
    let features = flags.features.unwrap_or_else(Features::all);
    // The summary describes the module's structure, and is printed for an invalid module too; a
    // malformed body is a decode failure, with no summary, as before the one-pass read.
    let structure = parsed.module().clone();
    let verdict = parsed.validate(&features);
    let ok = match verdict {
        Err(module::LoadError::Decode(e)) => {
            eprintln!("wasmrt: {}: decode failed{}: {e}", loaded.path, at_offset());
            return ExitCode::FAILURE;
        }
        Err(module::LoadError::Invalid(e)) => print_summary(&loaded.path, &structure, Err(e)),
        Ok(m) => print_summary(&loaded.path, &m, Ok(())),
    };
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Why a run with `--preload` could not start. `Reported` means the message is already on stderr.
enum PreloadError {
    Reported,
    Message(String),
}

/// `--preload NAME=PATH` (contract v51): instantiate the main module `md` after the preloaded ones, in one store.
///
/// Each preload is read, put through the pin gate and validated exactly as the main module is (a preload RUNS:
/// its start function executes), then instantiated and published under `NAME`, so the main module and every
/// later preload import its exports from that name. `wasi`, in a WASI run, is the fallback for any other
/// import, as `wasi::link` gives it to a module run alone. The main module comes back wrapped as an
/// [`Instance`], so the rest of the run does not know preloads were there.
fn instantiate_with_preloads(
    md: Module,
    flags: &HostFlags,
    features: &Features,
    wasi: Option<&wasmrt_core::wasi::SharedCtx>,
) -> Result<Instance, PreloadError> {
    let mut store = interp::Store::with_limits(flags.limits());
    let mut linker = wasmrt_core::linker::Linker::new();
    if let Some(ctx) = wasi {
        wasmrt_core::wasi::add_to_linker(&mut linker, ctx);
    }
    for (name, path) in &flags.preloads {
        let loaded = load_module(path).map_err(|e| PreloadError::Message(format!("--preload {name}: {e}")))?;
        if !verify_gate(&loaded, &flags.verify) {
            return Err(PreloadError::Reported);
        }
        let pre = load_valid(path, &loaded.bytes, None, features).ok_or(PreloadError::Reported)?;
        let id = match linker.instantiate(&mut store, pre) {
            Ok(Ok(id)) => id,
            Ok(Err(trap)) => return Err(PreloadError::Message(format!("--preload {name}: {path}: instantiation failed: {trap}"))),
            Err(e) => return Err(PreloadError::Message(format!("--preload {name}: {path}: cannot link: {e}"))),
        };
        linker.define_instance(name, id);
    }
    let id = match linker.instantiate(&mut store, md) {
        Ok(Ok(id)) => id,
        Ok(Err(trap)) => return Err(PreloadError::Message(format!("instantiation failed: {trap}"))),
        Err(e) => return Err(PreloadError::Message(format!("cannot link: {e}"))),
    };
    Ok(Instance::from_store(store, id).expect("the id was issued by this store"))
}

/// Decode and validate a loaded module in one pass (`module::decode_validated`, as wasmtime reads one),
/// finishing `parsed` when the caller has read its structure already. Reports a refusal and returns
/// `None`: a malformed module as "decode failed at offset N", an invalid one in wasmtime's words.
fn load_valid(path: &str, bytes: &[u8], parsed: Option<module::Parsed<'_>>, features: &Features) -> Option<Module> {
    let parsed = match parsed {
        Some(p) => p,
        None => match module::parse(bytes) {
            Ok(p) => p,
            Err(e) => {
                // The same report on every path (review P1, 2026-11-23: one had no offset).
                eprintln!("wasmrt: {path}: decode failed{}: {e}", at_offset());
                return None;
            }
        },
    };
    match parsed.validate(features) {
        Ok(m) => Some(m),
        Err(module::LoadError::Decode(e)) => {
            eprintln!("wasmrt: {path}: decode failed{}: {e}", at_offset());
            None
        }
        Err(module::LoadError::Invalid(e)) => {
            eprintln!("wasmrt: {path}: {}", invalidity_report(&e));
            None
        }
    }
}


/// Print the summary and the validation verdict; `true` iff the module VALIDATED.
///
/// 🔒 **Judged under `--features`, not under everything wasmrt can do** (the caller validates). This called `validate(m)`
/// — `Features::all()` — so `wasmrt --features mvp simd.wasm` printed `validation OK` for a
/// module full of `v128`. §4.10 again: parsing a flag proves it was ACCEPTED, not APPLIED.
fn print_summary(path: &str, m: &Module, verdict: Result<(), ValidateError>) -> bool {
    let defined_funcs = m.functions.len();
    let imported_funcs = m.imported_func_count() as usize;
    println!("{path}: WebAssembly module (version {})", m.version);
    println!("  sections   {}", m.sections.len());
    println!("  types      {}", m.comp_types.len());
    println!(
        "  functions  {} ({imported_funcs} imported + {defined_funcs} defined)",
        imported_funcs + defined_funcs
    );
    println!("  memories   {}", m.memories.len());
    println!("  tables     {}", m.tables.len());
    println!("  globals    {}", m.globals.len());
    println!("  imports    {}", m.imports.len());
    println!("  exports    {}", m.exports.len());
    println!("  data segs  {}", m.data.len());
    println!("  elem segs  {}", m.elements.len());
    if let Some(s) = m.start {
        println!("  start      func {s}");
    }
    if !m.exports.is_empty() {
        println!("  exported:");
        for e in &m.exports {
            let kind = match e.ty {
                Extern::Func(_) => "func",
                Extern::Table(_) => "table",
                Extern::Memory(_) => "memory",
                Extern::Global(_) => "global",
                Extern::Tag(_) => "tag",
            };
            println!("    {kind:<7} {}", e.name);
        }
    }
    match verdict {
        Ok(()) => {
            println!("  validation OK");
            true
        }
        // Deferred typing arm — not a verdict on the module, a gap in the validator. Still
        // NON-ZERO: a caller using this command as a validity gate must not pass a module
        // nobody checked (that direction fails open).
        Err(ValidateError::UnsupportedValidation) => {
            println!("  validation SKIPPED (uses a construct the validator can't check yet)");
            false
        }
        // Name the function when the failure was inside one. A bare `TypeMismatch` for a module
        // with twenty bodies is a verdict without a diagnosis — localizing one by hand is what
        // T9a#9 cost before this existed.
        Err(e) => {
            println!("  validation FAILED: {}", invalidity_report(&e));
            false
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    /// 🔒 The owner's anti-silent-disarm rule (`interop.md` §3.3): a swap must never be able to turn
    /// verification off without saying so. The shared path wins, our legacy path is a fallback, and
    /// finding only the SIBLING's DB is a case of its own rather than "unarmed".
    #[test]
    fn a_swap_cannot_disarm_verification_in_silence() {
        let ours = std::vec![String::from("/etc/wasmtk/pins"), String::from("/etc/wasmrt/pins")];
        let sibling = "/etc/wazmrt/pins";
        let only = |want: &'static str| move |p: &str| p == want;

        assert_eq!(
            choose_db(&ours, sibling, only("/etc/wasmtk/pins")),
            DbChoice::Use(String::from("/etc/wasmtk/pins")),
            "the shared path is preferred"
        );
        assert_eq!(
            choose_db(&ours, sibling, only("/etc/wasmrt/pins")),
            DbChoice::Use(String::from("/etc/wasmrt/pins")),
            "our own path still works as a fallback"
        );
        assert_eq!(
            choose_db(&ours, sibling, only("/etc/wazmrt/pins")),
            DbChoice::NoneButSiblingHasOne,
            "ONLY the sibling has one — this must be said out loud, not silently unarmed"
        );
        assert_eq!(choose_db(&ours, sibling, |_| false), DbChoice::None);
        // The shared path wins even when every path has a DB, so both runtimes read the same one.
        assert_eq!(
            choose_db(&ours, sibling, |_| true),
            DbChoice::Use(String::from("/etc/wasmtk/pins"))
        );
    }

    /// 🔒 Absent is fine; UNREADABLE is a refusal. A DB that exists but cannot be read must not
    /// read as "unarmed" — that is the fail-open mirror of the malformed-DB rule. A directory
    /// stands in for the unreadable file here, because it is the one shape that fails to read as
    /// a string on every platform without needing privileges to set up.
    #[test]
    fn a_pin_db_that_exists_but_cannot_be_read_is_an_error_not_unarmed() {
        let dir = std::env::temp_dir().join(format!("wasmrt_pin_db_unreadable_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        let err = read_db_file(dir.to_str().unwrap()).expect_err("a directory is not a DB");
        assert!(err.contains("cannot read the pin DB"), "{err}");

        let missing = std::env::temp_dir().join("wasmrt_pin_db_does_not_exist");
        let _ = std::fs::remove_file(&missing);
        assert_eq!(read_db_file(missing.to_str().unwrap()), Ok(None), "absent is fine");

        let present = std::env::temp_dir().join(format!("wasmrt_pin_db_present_{}", std::process::id()));
        std::fs::write(&present, b"# mode: warn\n").expect("write");
        let read = read_db_file(present.to_str().unwrap());
        // Leave nothing in the system temp folder (review I10; letter H43).
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&present);
        assert_eq!(read, Ok(Some(String::from("# mode: warn\n"))));
    }

    /// Both separators, and a Windows drive letter is not a separator (the reason `::` exists).
    #[test]
    fn preopen_specs_split_the_way_both_runtimes_spell_them() {
        assert_eq!(split_preopen("."), (String::from("."), String::from(".")));
        assert_eq!(split_preopen(".:/g"), (String::from("."), String::from("/g")));
        assert_eq!(split_preopen(".::/g"), (String::from("."), String::from("/g")));
        assert_eq!(
            split_preopen("C:\\data"),
            (String::from("C:\\data"), String::from("C:\\data")),
            "a drive letter is not a separator"
        );
        assert_eq!(
            split_preopen("C:\\data:/d"),
            (String::from("C:\\data"), String::from("/d"))
        );
    }

    #[test]
    fn sizes_accept_the_suffixes_the_sibling_documents() {
        assert_eq!(parse_size("512M"), Some(512 * 1024 * 1024));
        assert_eq!(parse_size("2G"), Some(2 * 1024 * 1024 * 1024));
        assert_eq!(parse_size("100000"), Some(100_000));
        assert_eq!(parse_size("0"), Some(0));
        assert_eq!(parse_size("lots"), None);
        assert_eq!(parse_size(""), None);
    }
}
