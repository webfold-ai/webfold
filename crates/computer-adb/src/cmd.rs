use crate::b64;
use computer_mobile_core::{PackageName, Rotation, SafeUrl};
use std::fmt;

/// Longest [`SafeArg`].
pub const MAX_SAFE_ARG_LEN: usize = 128;
/// Most arguments of an [`AdbCmd::AppProcess`].
pub const MAX_ARGS: usize = 32;
/// Most bytes of an install or a pushed file.
pub const MAX_PUSH_BYTES: u64 = 512 * 1024 * 1024;
/// Largest `wm size` edge.
const MAX_EDGE: u16 = 4096;
const MIN_EDGE: u16 = 200;
const MIN_DPI: u16 = 72;
const MAX_DPI: u16 = 640;

/// The one service that opens a URL: a fixed script. The URL is not in it; it is the base64 line
/// that follows on stdin.
pub const URL_SERVICE: &str = "exec:sh -c 'IFS= read -r b; u=$(printf %s \"$b\" | base64 -d) || exit 1; exec am start -a android.intent.action.VIEW -d \"$u\"'";
const UIDUMP_JAR: &str = "/data/local/tmp/tc-uidump.jar";
/// Where both dumpers write the hierarchy, and where [`AdbCmd::CatDump`] reads it from. (`exec:`
/// has no terminal, so `/dev/tty` is not an option, and a socket cannot be opened as
/// `/dev/stdout`.)
pub const DUMP_FILE: &str = "/data/local/tmp/tc-dump.xml";
/// The only options the scrcpy server is ever started with (the keys of `key=value` arguments).
const SCRCPY_KEYS: [&str; 19] = [
    "scid",
    "log_level",
    "video",
    "audio",
    "control",
    "tunnel_forward",
    "send_dummy_byte",
    "send_device_meta",
    "send_frame_meta",
    "send_codec_meta",
    "video_codec",
    "max_size",
    "video_bit_rate",
    "max_fps",
    "clipboard_autosync",
    "power_on",
    "stay_awake",
    "show_touches",
    "cleanup",
];
const SCRCPY_JAR: &str = "/data/local/tmp/scrcpy-server.jar";

/// A command-line argument that cannot carry shell syntax: `[A-Za-z0-9._:/@=-]`, 1..=128 bytes,
/// not starting with `-` (so it can never be read as an option).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SafeArg(String);

impl SafeArg {
    /// Validates `s`.
    pub fn new(s: &str) -> Option<Self> {
        let ok = !s.is_empty()
            && s.len() <= MAX_SAFE_ARG_LEN
            && !s.starts_with('-')
            && s.bytes().all(|b| {
                b.is_ascii_alphanumeric()
                    || matches!(b, b'.' | b'_' | b':' | b'/' | b'@' | b'=' | b'-')
            });
        ok.then(|| Self(s.to_string()))
    }

    /// The argument.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A jar `app_process` may run. A closed set: no path is ever caller-supplied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Jar {
    /// The scrcpy server (`/data/local/tmp/scrcpy-server.jar`).
    ScrcpyServer,
    /// The `TreeDump` helper (`/data/local/tmp/tc-uidump.jar`, with the framework's
    /// `uiautomator.jar` appended to the class path).
    UiDump,
}

impl Jar {
    fn classpath(self) -> String {
        match self {
            Jar::ScrcpyServer => SCRCPY_JAR.to_string(),
            Jar::UiDump => format!("{UIDUMP_JAR}:/system/framework/uiautomator.jar"),
        }
    }

    fn app_process_dir(self) -> &'static str {
        match self {
            Jar::ScrcpyServer => "/",
            Jar::UiDump => "/system/bin",
        }
    }
}

/// The main class `app_process` runs; tied to its jar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppClass {
    /// `com.genymobile.scrcpy.Server`.
    ScrcpyServer,
    /// `dev.tapflow.uidump.TreeDump`.
    TreeDump,
}

impl AppClass {
    fn name(self) -> &'static str {
        match self {
            AppClass::ScrcpyServer => "com.genymobile.scrcpy.Server",
            AppClass::TreeDump => "dev.tapflow.uidump.TreeDump",
        }
    }

    fn jar(self) -> Jar {
        match self {
            AppClass::ScrcpyServer => Jar::ScrcpyServer,
            AppClass::TreeDump => Jar::UiDump,
        }
    }
}

/// Where a pushed file goes. A closed set of fixed device paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PushTarget {
    /// The scrcpy server jar.
    ScrcpyServer,
    /// The `TreeDump` jar.
    UiDump,
}

impl PushTarget {
    fn path(self) -> &'static str {
        match self {
            PushTarget::ScrcpyServer => SCRCPY_JAR,
            PushTarget::UiDump => UIDUMP_JAR,
        }
    }
}

/// What `svc` toggles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SvcTarget {
    /// Wi-Fi.
    Wifi,
    /// Mobile data.
    Data,
}

/// Every command the platform sends to a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdbCmd {
    /// `getprop sys.boot_completed`.
    BootCompleted,
    /// `wm size` (read).
    WmSizeGet,
    /// `wm size WxH`.
    WmSizeSet {
        /// Width, 200..=4096.
        w: u16,
        /// Height, 200..=4096.
        h: u16,
    },
    /// `wm size reset`.
    WmSizeReset,
    /// `wm density` (read).
    WmDensityGet,
    /// `wm density N`.
    WmDensitySet {
        /// Density, 72..=640.
        dpi: u16,
    },
    /// `wm density reset`.
    WmDensityReset,
    /// `wm user-rotation lock N`.
    UserRotationLock(Rotation),
    /// `settings get system user_rotation` (read-back for a rotation).
    UserRotationGet,
    /// `screencap` (raw frame with a header).
    Screencap,
    /// `uiautomator dump <DUMP_FILE>`.
    UiautomatorDump,
    /// `cat <DUMP_FILE>`: reads back what a dumper wrote.
    CatDump,
    /// `CLASSPATH=<jar> app_process <dir> <class> <args...>`.
    AppProcess {
        /// The class (and through it, the jar).
        class: AppClass,
        /// Arguments, each a [`SafeArg`].
        args: Vec<SafeArg>,
    },
    /// Opens a URL through a fixed script; the URL is base64 on stdin.
    OpenUrl(SafeUrl),
    /// `cmd package install -S <size> -r`, the APK on stdin.
    InstallStream {
        /// APK size in bytes.
        size: u64,
    },
    /// `pm clear <package>`.
    PmClear(PackageName),
    /// `svc wifi|data enable|disable`.
    Svc {
        /// What to toggle.
        target: SvcTarget,
        /// Enable (true) or disable.
        enable: bool,
    },
    /// `cmd wifi status` (read-back).
    WifiStatus,
    /// `settings get global mobile_data` (read-back).
    MobileDataGet,
    /// `head -c <size> > <fixed path>`, the file on stdin.
    Push {
        /// Where.
        target: PushTarget,
        /// File size in bytes.
        size: u64,
    },
}

/// What the client must write to the command's stdin after the service is accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stdin {
    /// Nothing.
    None,
    /// These exact bytes (the base64 line of a URL).
    Fixed(Vec<u8>),
    /// A stream of exactly this many bytes supplied by the caller (an APK, a jar).
    Stream(u64),
}

/// A rendered command: the adb service string and what goes on its stdin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// The adb service string (`exec:...`).
    pub service: String,
    /// Stdin.
    pub stdin: Stdin,
}

/// Why a service string is not in the vocabulary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reject(pub &'static str);

impl fmt::Display for Reject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not in the command vocabulary: {}", self.0)
    }
}

impl std::error::Error for Reject {}

impl AdbCmd {
    /// The adb service string.
    pub fn service(&self) -> String {
        self.request().service
    }

    /// Renders the command.
    pub fn request(&self) -> Request {
        let exec = |s: String| Request {
            service: format!("exec:{s}"),
            stdin: Stdin::None,
        };
        match self {
            AdbCmd::BootCompleted => exec("getprop sys.boot_completed".into()),
            AdbCmd::WmSizeGet => exec("wm size".into()),
            AdbCmd::WmSizeSet { w, h } => exec(format!("wm size {w}x{h}")),
            AdbCmd::WmSizeReset => exec("wm size reset".into()),
            AdbCmd::WmDensityGet => exec("wm density".into()),
            AdbCmd::WmDensitySet { dpi } => exec(format!("wm density {dpi}")),
            AdbCmd::WmDensityReset => exec("wm density reset".into()),
            AdbCmd::UserRotationLock(r) => {
                exec(format!("wm user-rotation lock {}", r.quarter_turns()))
            }
            AdbCmd::UserRotationGet => exec("settings get system user_rotation".into()),
            AdbCmd::Screencap => exec("screencap".into()),
            AdbCmd::UiautomatorDump => exec(format!("uiautomator dump {DUMP_FILE}")),
            AdbCmd::CatDump => exec(format!("cat {DUMP_FILE}")),
            AdbCmd::AppProcess { class, args } => {
                let mut s = format!(
                    "CLASSPATH={} app_process {} {}",
                    class.jar().classpath(),
                    class.jar().app_process_dir(),
                    class.name()
                );
                for a in args {
                    s.push(' ');
                    s.push_str(a.as_str());
                }
                exec(s)
            }
            AdbCmd::OpenUrl(u) => {
                let mut line = b64::encode(u.as_str().as_bytes()).into_bytes();
                line.push(b'\n');
                Request {
                    service: URL_SERVICE.to_string(),
                    stdin: Stdin::Fixed(line),
                }
            }
            AdbCmd::InstallStream { size } => Request {
                service: format!("exec:cmd package install -S {size} -r"),
                stdin: Stdin::Stream(*size),
            },
            AdbCmd::PmClear(p) => exec(format!("pm clear {}", p.as_str())),
            AdbCmd::Svc { target, enable } => exec(format!(
                "svc {} {}",
                match target {
                    SvcTarget::Wifi => "wifi",
                    SvcTarget::Data => "data",
                },
                if *enable { "enable" } else { "disable" }
            )),
            AdbCmd::WifiStatus => exec("cmd wifi status".into()),
            AdbCmd::MobileDataGet => exec("settings get global mobile_data".into()),
            AdbCmd::Push { target, size } => Request {
                service: format!("exec:head -c {size} > {}", target.path()),
                stdin: Stdin::Stream(*size),
            },
        }
    }

    /// Checks the values that have ranges (sizes, densities, argument counts). Rendering does not
    /// check; the client calls this before sending.
    pub fn check(&self) -> Result<(), Reject> {
        match self {
            AdbCmd::WmSizeSet { w, h }
                if !(MIN_EDGE..=MAX_EDGE).contains(w) || !(MIN_EDGE..=MAX_EDGE).contains(h) =>
            {
                Err(Reject("wm size out of range"))
            }
            AdbCmd::WmDensitySet { dpi } if !(MIN_DPI..=MAX_DPI).contains(dpi) => {
                Err(Reject("wm density out of range"))
            }
            AdbCmd::AppProcess { args, .. } if args.len() > MAX_ARGS => {
                Err(Reject("too many arguments"))
            }
            AdbCmd::AppProcess {
                class: AppClass::TreeDump,
                args,
            } => {
                // `<out file> <idle ms>`: the output path is fixed, so the helper cannot be
                // pointed at another file.
                match args.as_slice() {
                    [out, idle]
                        if out.as_str() == DUMP_FILE
                            && idle.as_str().len() <= 5
                            && idle.as_str().bytes().all(|b| b.is_ascii_digit()) =>
                    {
                        Ok(())
                    }
                    _ => Err(Reject("TreeDump arguments")),
                }
            }
            AdbCmd::AppProcess {
                class: AppClass::ScrcpyServer,
                args,
            } => {
                // The version, then `key=value` options from the pinned list only.
                let mut it = args.iter();
                if it.next().map(SafeArg::as_str) != Some("3.3") {
                    return Err(Reject("scrcpy version"));
                }
                for a in it {
                    let ok = a.as_str().split_once('=').is_some_and(|(k, v)| {
                        SCRCPY_KEYS.contains(&k)
                            && !v.is_empty()
                            && v.bytes()
                                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
                    });
                    if !ok {
                        return Err(Reject("scrcpy option"));
                    }
                }
                Ok(())
            }
            AdbCmd::InstallStream { size } | AdbCmd::Push { size, .. }
                if *size == 0 || *size > MAX_PUSH_BYTES =>
            {
                Err(Reject("size out of range"))
            }
            _ => Ok(()),
        }
    }

    /// The inverse of [`AdbCmd::service`]: parses a service string, accepting **only** the
    /// canonical image of the encoder. `stdin` is the bytes that followed it (needed to recover a
    /// URL). Anything else, whatever it would do on a shell, is a [`Reject`].
    pub fn parse_service(service: &str, stdin: &[u8]) -> Result<AdbCmd, Reject> {
        let cmd = Self::parse_inner(service, stdin)?;
        cmd.check()?;
        // Canonical: re-rendering gives back exactly what was sent.
        if cmd.request().service != service {
            return Err(Reject("not canonical"));
        }
        Ok(cmd)
    }

    fn parse_inner(service: &str, stdin: &[u8]) -> Result<AdbCmd, Reject> {
        let rest = service
            .strip_prefix("exec:")
            .ok_or(Reject("not an exec service"))?;
        if service == URL_SERVICE {
            let line = stdin.strip_suffix(b"\n").ok_or(Reject("url line"))?;
            let text = std::str::from_utf8(line).map_err(|_| Reject("url line"))?;
            let url = b64::decode(text).ok_or(Reject("url base64"))?;
            let url = std::str::from_utf8(&url).map_err(|_| Reject("url text"))?;
            return SafeUrl::parse(url)
                .map(AdbCmd::OpenUrl)
                .ok_or(Reject("url"));
        }
        let num = |s: &str| -> Result<u64, Reject> {
            if s.is_empty() || s.len() > 10 || !s.bytes().all(|b| b.is_ascii_digit()) {
                return Err(Reject("number"));
            }
            s.parse().map_err(|_| Reject("number"))
        };
        let words: Vec<&str> = rest.split(' ').collect();
        match words.as_slice() {
            ["getprop", "sys.boot_completed"] => Ok(AdbCmd::BootCompleted),
            ["wm", "size"] => Ok(AdbCmd::WmSizeGet),
            ["wm", "size", "reset"] => Ok(AdbCmd::WmSizeReset),
            ["wm", "size", wh] => {
                let (w, h) = wh.split_once('x').ok_or(Reject("wm size"))?;
                Ok(AdbCmd::WmSizeSet {
                    w: u16::try_from(num(w)?).map_err(|_| Reject("number"))?,
                    h: u16::try_from(num(h)?).map_err(|_| Reject("number"))?,
                })
            }
            ["wm", "density"] => Ok(AdbCmd::WmDensityGet),
            ["wm", "density", "reset"] => Ok(AdbCmd::WmDensityReset),
            ["wm", "density", n] => Ok(AdbCmd::WmDensitySet {
                dpi: u16::try_from(num(n)?).map_err(|_| Reject("number"))?,
            }),
            ["wm", "user-rotation", "lock", n] => {
                let n = u8::try_from(num(n)?).map_err(|_| Reject("number"))?;
                Rotation::new(n)
                    .map(AdbCmd::UserRotationLock)
                    .ok_or(Reject("rotation"))
            }
            ["settings", "get", "system", "user_rotation"] => Ok(AdbCmd::UserRotationGet),
            ["screencap"] => Ok(AdbCmd::Screencap),
            ["uiautomator", "dump", path] if *path == DUMP_FILE => Ok(AdbCmd::UiautomatorDump),
            ["cat", path] if *path == DUMP_FILE => Ok(AdbCmd::CatDump),
            ["pm", "clear", p] => PackageName::parse(p)
                .map(AdbCmd::PmClear)
                .ok_or(Reject("package")),
            ["svc", t, e] => {
                let target = match *t {
                    "wifi" => SvcTarget::Wifi,
                    "data" => SvcTarget::Data,
                    _ => return Err(Reject("svc target")),
                };
                let enable = match *e {
                    "enable" => true,
                    "disable" => false,
                    _ => return Err(Reject("svc verb")),
                };
                Ok(AdbCmd::Svc { target, enable })
            }
            ["cmd", "wifi", "status"] => Ok(AdbCmd::WifiStatus),
            ["settings", "get", "global", "mobile_data"] => Ok(AdbCmd::MobileDataGet),
            ["cmd", "package", "install", "-S", n, "-r"] => {
                Ok(AdbCmd::InstallStream { size: num(n)? })
            }
            ["head", "-c", n, ">", path] => {
                let target = [PushTarget::ScrcpyServer, PushTarget::UiDump]
                    .into_iter()
                    .find(|t| t.path() == *path)
                    .ok_or(Reject("push target"))?;
                Ok(AdbCmd::Push {
                    target,
                    size: num(n)?,
                })
            }
            [env, "app_process", dir, class, args @ ..] => {
                let cp = env
                    .strip_prefix("CLASSPATH=")
                    .ok_or(Reject("app_process"))?;
                let class = [AppClass::ScrcpyServer, AppClass::TreeDump]
                    .into_iter()
                    .find(|c| c.name() == *class)
                    .ok_or(Reject("app class"))?;
                if cp != class.jar().classpath() || *dir != class.jar().app_process_dir() {
                    return Err(Reject("app_process class path"));
                }
                let args = args
                    .iter()
                    .map(|a| SafeArg::new(a).ok_or(Reject("argument")))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(AdbCmd::AppProcess { class, args })
            }
            _ => Err(Reject("unknown command")),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn sample() -> Vec<AdbCmd> {
        vec![
            AdbCmd::BootCompleted,
            AdbCmd::WmSizeGet,
            AdbCmd::WmSizeSet { w: 1080, h: 2400 },
            AdbCmd::WmSizeReset,
            AdbCmd::WmDensityGet,
            AdbCmd::WmDensitySet { dpi: 420 },
            AdbCmd::WmDensityReset,
            AdbCmd::UserRotationLock(Rotation::new(3).unwrap()),
            AdbCmd::UserRotationGet,
            AdbCmd::Screencap,
            AdbCmd::UiautomatorDump,
            AdbCmd::CatDump,
            AdbCmd::AppProcess {
                class: AppClass::ScrcpyServer,
                args: ["3.3", "scid=0a1b2c3d", "log_level=warn"]
                    .iter()
                    .map(|a| SafeArg::new(a).unwrap())
                    .collect(),
            },
            AdbCmd::AppProcess {
                class: AppClass::TreeDump,
                args: [DUMP_FILE, "1000"]
                    .iter()
                    .map(|a| SafeArg::new(a).unwrap())
                    .collect(),
            },
            AdbCmd::OpenUrl(SafeUrl::parse("https://example.com/a?b=c&d=e#f").unwrap()),
            AdbCmd::InstallStream { size: 123_456 },
            AdbCmd::PmClear(PackageName::parse("com.example.app").unwrap()),
            AdbCmd::Svc {
                target: SvcTarget::Wifi,
                enable: false,
            },
            AdbCmd::Svc {
                target: SvcTarget::Data,
                enable: true,
            },
            AdbCmd::WifiStatus,
            AdbCmd::MobileDataGet,
            AdbCmd::Push {
                target: PushTarget::UiDump,
                size: 99,
            },
            AdbCmd::Push {
                target: PushTarget::ScrcpyServer,
                size: 1,
            },
        ]
    }

    #[test]
    fn every_command_round_trips_through_its_service_string() {
        for c in sample() {
            let r = c.request();
            let stdin = match &r.stdin {
                Stdin::Fixed(b) => b.clone(),
                _ => vec![],
            };
            assert_eq!(
                AdbCmd::parse_service(&r.service, &stdin),
                Ok(c.clone()),
                "{}",
                r.service
            );
        }
    }

    #[test]
    fn safe_args_cannot_carry_shell_syntax_or_look_like_options() {
        for ok in ["a", "scid=0a1b2c3d", "/dev/tty", "a.b_c:d/e@f=g-h", "3.3"] {
            assert!(SafeArg::new(ok).is_some(), "{ok}");
        }
        for bad in [
            "",
            "-r",
            "--help",
            "a b",
            "a;b",
            "a|b",
            "a&b",
            "a$b",
            "a`b",
            "a\"b",
            "a'b",
            "a\\b",
            "a>b",
            "a<b",
            "a(b",
            "a)b",
            "a*b",
            "a?b",
            "a!b",
            "a#b",
            "a~b",
            "a{b",
            "a\nb",
            "a\tb",
            "a\0b",
            "a%b",
            "a+b",
            "a,b",
            "é",
            &"a".repeat(MAX_SAFE_ARG_LEN + 1),
        ] {
            assert!(SafeArg::new(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn ranges_are_checked() {
        assert!(AdbCmd::WmSizeSet { w: 100, h: 1000 }.check().is_err());
        assert!(AdbCmd::WmSizeSet { w: 1000, h: 5000 }.check().is_err());
        assert!(AdbCmd::WmDensitySet { dpi: 10 }.check().is_err());
        assert!(AdbCmd::WmDensitySet { dpi: 1000 }.check().is_err());
        assert!(AdbCmd::InstallStream { size: 0 }.check().is_err());
        assert!(AdbCmd::Push {
            target: PushTarget::UiDump,
            size: MAX_PUSH_BYTES + 1
        }
        .check()
        .is_err());
        let many = (0..=MAX_ARGS).map(|_| SafeArg::new("a").unwrap()).collect();
        assert!(AdbCmd::AppProcess {
            class: AppClass::TreeDump,
            args: many
        }
        .check()
        .is_err());
    }

    #[test]
    fn the_url_goes_in_stdin_as_base64_and_never_in_the_service() {
        let c = AdbCmd::OpenUrl(SafeUrl::parse("https://example.com/p?token=SECRET").unwrap());
        let r = c.request();
        assert!(!r.service.contains("SECRET") && !r.service.contains("example"));
        match r.stdin {
            Stdin::Fixed(b) => {
                let line = String::from_utf8(b).unwrap();
                assert!(line.ends_with('\n'));
                assert_eq!(
                    String::from_utf8(b64::decode(line.trim_end()).unwrap()).unwrap(),
                    "https://example.com/p?token=SECRET"
                );
            }
            other => panic!("{other:?}"),
        }
    }
}
