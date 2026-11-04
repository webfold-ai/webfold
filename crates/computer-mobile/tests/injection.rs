#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The injection corpus.
//!
//! tapflow's `open-url` builds a shell command from the URL; this stack must not inherit that. Three
//! lines of defence are tested separately, and then together:
//!
//! 1. every value that can reach an adb command is validated into a type that cannot carry shell
//!    syntax, and hostile text is refused there;
//! 2. what the encoder produces is canonical, so the strict fake server (the same parser a real
//!    gateway could run) accepts exactly the encoder's image and nothing else;
//! 3. a small shell tokenizer, written here, shows that the rendered command lines contain no
//!    unquoted metacharacter, so the device's `sh -c` could only ever see the words that were meant.

use computer_mobile::adb::fake::{FakeAdbServer, SimpleAndroid};
use computer_mobile::adb::{
    AdbClient, AdbCmd, AppClass, ClientConfig, PushTarget, SafeArg, SvcTarget,
};
use computer_mobile::{ApkDigest, PackageName, Rotation, SafeUrl};
use std::io::{Read, Write};
use std::net::TcpStream;

/// Hostile strings: every metacharacter the Bourne family gives meaning to, command substitution in
/// both spellings, option injection, newlines and NULs, quoting tricks, globbing, redirection,
/// path traversal, and non-ASCII.
fn corpus() -> Vec<String> {
    let mut v: Vec<String> = [
        "; reboot",
        "&& reboot",
        "|| reboot",
        "| sh",
        "& reboot &",
        "`reboot`",
        "$(reboot)",
        "${IFS}reboot",
        "$IFS",
        "$0",
        "$$",
        "\nreboot",
        "\r\nreboot",
        "a\0b",
        "'; reboot; '",
        "\"; reboot; \"",
        "\\",
        "\\'",
        "'",
        "\"",
        "-rf",
        "--help",
        "-S 1",
        "> /sdcard/x",
        ">> /sdcard/x",
        "< /etc/hosts",
        "2>&1",
        "*",
        "?",
        "[a-z]",
        "{a,b}",
        "~",
        "~root",
        "!",
        "!!",
        "#",
        "a # b",
        "(",
        ")",
        "( reboot )",
        "../../../etc/passwd",
        "/data/../system",
        "a b",
        "a\tb",
        " ",
        "  leading",
        "trailing  ",
        "é",
        "日本語",
        "\u{202e}",
        "\u{feff}",
        "%s%s%s",
        "%n",
        "$(printf '\\x72eboot')",
        "`printf '\\x72eboot'`",
        "a=b c=d",
        "FOO=bar reboot",
        "com.a.b;reboot",
        "com.a.b$(id)",
        "com.a.b`id`",
        "com.a.b\nid",
        "com.a.b -r",
        "-r com.a.b",
        "1; reboot",
        "1\nreboot",
        "scid=00000000 --some-option",
        "audio=true;id",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    v.push("a".repeat(100_000));
    for c in " \t\n\r;&|<>()$`\\\"'*?[]{}~!#%^=+,:@/-.\0".chars() {
        v.push(format!("com.example{c}app"));
        v.push(format!("x{c}"));
        v.push(format!("{c}x"));
        v.push(format!("https://example.com/{c}"));
        v.push(format!("https://example.com/?q={c}"));
        v.push(format!("https://exa{c}mple.com/"));
    }
    v
}

// ---- 1. construction ------------------------------------------------------------------------

#[test]
fn hostile_text_is_refused_where_values_are_made() {
    let mut accepted_args = 0;
    for h in corpus() {
        if let Some(a) = SafeArg::new(&h) {
            accepted_args += 1;
            assert!(
                a.as_str()
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".:_/@=-".contains(&b))
                    && !a.as_str().starts_with('-'),
                "{h:?}"
            );
        }
        if let Some(p) = PackageName::parse(&h) {
            assert!(
                p.as_str()
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._".contains(&b)),
                "{h:?}"
            );
        }
        if let Some(u) = SafeUrl::parse(&h) {
            // Whatever is accepted has none of the characters a shell, a quoted string or a
            // command substitution needs.
            assert!(
                !u.as_str()
                    .chars()
                    .any(|c| "\n\r\0`$\\\"'; |<>(){}[]*!^".contains(c)
                        || c.is_control()
                        || !c.is_ascii()),
                "{h:?} -> {}",
                u.as_str()
            );
        }
        assert!(ApkDigest::parse(&h).is_none(), "{h:?}");
    }
    // The corpus really exercised acceptance too (a corpus that is all rejections proves little).
    assert!(accepted_args > 0);
}

// ---- 3. a shell tokenizer, to read the rendered lines the way sh would -------------------------

#[derive(Debug, PartialEq)]
enum Sh {
    Argv(Vec<String>),
    Unsafe(String),
}

/// Splits a command line into words the way a POSIX shell would, but refuses (instead of acting on)
/// any unquoted metacharacter, expansion, assignment-after-the-first-word, or redirection.
fn sh_words(line: &str) -> Sh {
    let mut words: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut q: Option<char> = None;
    for (i, c) in line.chars().enumerate() {
        match q {
            Some('\'') => {
                if c == '\'' {
                    q = None;
                } else {
                    cur.push(c);
                }
            }
            Some(_) => match c {
                '"' => q = None,
                '$' | '`' | '\\' => {
                    return Sh::Unsafe(format!("expansion in double quotes at {i}"))
                }
                _ => cur.push(c),
            },
            None => match c {
                ' ' => {
                    if in_word {
                        words.push(std::mem::take(&mut cur));
                        in_word = false;
                    }
                }
                '\'' | '"' => {
                    q = Some(c);
                    in_word = true;
                }
                ';' | '&' | '|' | '<' | '>' | '(' | ')' | '$' | '`' | '\\' | '\n' | '\r' | '*'
                | '?' | '[' | ']' | '{' | '}' | '~' | '!' | '#' | '\t' | '\0' => {
                    return Sh::Unsafe(format!("{c:?} at {i}"))
                }
                _ => {
                    cur.push(c);
                    in_word = true;
                }
            },
        }
    }
    if q.is_some() {
        return Sh::Unsafe("unterminated quote".into());
    }
    if in_word {
        words.push(cur);
    }
    Sh::Argv(words)
}

#[test]
fn the_tokenizer_itself_catches_what_it_should() {
    assert_eq!(
        sh_words("pm clear com.a.b"),
        Sh::Argv(vec!["pm".into(), "clear".into(), "com.a.b".into()])
    );
    for bad in [
        "pm clear a;b",
        "a && b",
        "a | b",
        "a `b`",
        "a $(b)",
        "a > f",
        "a\nb",
        "a 'b",
        "a \"$x\"",
        "a*",
        "a ~",
        "a #c",
    ] {
        assert!(matches!(sh_words(bad), Sh::Unsafe(_)), "{bad}");
    }
    assert_eq!(
        sh_words("sh -c 'a; b'"),
        Sh::Argv(vec!["sh".into(), "-c".into(), "a; b".into()])
    );
}

/// Every command that can be built from values the corpus got past the validators.
/// Commands the platform could actually send: the ones that pass the command's own range and
/// vocabulary check. (Rendering alone accepts any [`SafeArg`] list; sending does not.)
fn sendable() -> Vec<AdbCmd> {
    commands_from_accepted_values()
        .into_iter()
        .filter(|c| c.check().is_ok())
        .collect()
}

fn commands_from_accepted_values() -> Vec<AdbCmd> {
    let mut out = vec![];
    for h in corpus() {
        if let Some(p) = PackageName::parse(&h) {
            out.push(AdbCmd::PmClear(p));
        }
        if let Some(a) = SafeArg::new(&h) {
            out.push(AdbCmd::AppProcess {
                class: AppClass::ScrcpyServer,
                args: vec![a.clone()],
            });
            out.push(AdbCmd::AppProcess {
                class: AppClass::TreeDump,
                args: vec![a.clone(), a],
            });
        }
        if let Some(u) = SafeUrl::parse(&h) {
            out.push(AdbCmd::OpenUrl(u));
        }
    }
    for w in [200u16, 1080, 4096] {
        out.push(AdbCmd::WmSizeSet { w, h: w });
    }
    for r in 0..4 {
        out.push(AdbCmd::UserRotationLock(Rotation::new(r).unwrap()));
    }
    for t in [SvcTarget::Wifi, SvcTarget::Data] {
        out.push(AdbCmd::Svc {
            target: t,
            enable: true,
        });
    }
    out.push(AdbCmd::InstallStream { size: 7 });
    out.push(AdbCmd::Push {
        target: PushTarget::UiDump,
        size: 9,
    });
    out
}

#[test]
fn every_rendered_line_is_read_by_a_shell_as_exactly_the_intended_words() {
    let cmds = commands_from_accepted_values();
    assert!(cmds.len() > 100);
    for c in cmds {
        let req = c.request();
        let line = req.service.strip_prefix("exec:").unwrap();
        match &c {
            // Fixed scripts: the whole service is a constant; no input byte is in it.
            AdbCmd::OpenUrl(u) => {
                assert_eq!(line, "sh -c 'IFS= read -r b; u=$(printf %s \"$b\" | base64 -d) || exit 1; exec am start -a android.intent.action.VIEW -d \"$u\"'");
                assert!(!line.contains(u.host()));
            }
            AdbCmd::Push { .. } => {
                // `head -c N > fixed-path`: a redirection by design, of a fixed path.
                assert!(
                    line.starts_with("head -c 9 > /data/local/tmp/tc-uidump.jar"),
                    "{line}"
                );
            }
            AdbCmd::AppProcess { args, .. } => {
                // `CLASSPATH=... app_process dir class args...`: the leading assignment is ours.
                let mut words = match sh_words(line) {
                    Sh::Argv(w) => w,
                    Sh::Unsafe(why) => panic!("{line}: {why}"),
                };
                assert!(words[0].starts_with("CLASSPATH="));
                words.drain(..4);
                assert_eq!(
                    words,
                    args.iter()
                        .map(|a| a.as_str().to_string())
                        .collect::<Vec<_>>(),
                    "{line}"
                );
            }
            _ => match sh_words(line) {
                Sh::Argv(w) => {
                    assert!(w.len() >= 2 && w.len() <= 6, "{line}");
                    // No word but the program names may start with '-' except fixed flags.
                    for word in &w[1..] {
                        assert!(
                            !word.starts_with('-') || ["-S", "-r"].contains(&word.as_str()),
                            "{line}"
                        );
                    }
                }
                Sh::Unsafe(why) => panic!("{line}: {why}"),
            },
        }
    }
}

// ---- 2. the strict server ------------------------------------------------------------------

fn raw(addr: std::net::SocketAddr, service: &str, stdin: &[u8]) -> Vec<u8> {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let send = |s: &mut TcpStream, p: &str| {
        s.write_all(format!("{:04x}{p}", p.len()).as_bytes())
            .unwrap()
    };
    send(&mut s, "host:transport:emulator-5554");
    let mut ok = [0u8; 4];
    s.read_exact(&mut ok).unwrap();
    assert_eq!(&ok, b"OKAY");
    send(&mut s, service);
    let _ = s.write_all(stdin);
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    out
}

#[test]
fn the_strict_server_runs_nothing_outside_the_vocabulary() {
    let dev = SimpleAndroid::new((1080, 2400));
    let srv = FakeAdbServer::start(dev.clone()).unwrap();
    let hostile = [
        "exec:id",
        "shell:id",
        "exec:sh",
        "exec:sh -c id",
        "exec:sh -c 'id'",
        "shell:pm clear com.a.b",
        "exec:pm clear com.a.b;reboot",
        "exec:pm clear com.a.b && reboot",
        "exec:pm clear com.a.b | sh",
        "exec:pm clear `reboot`",
        "exec:pm clear $(reboot)",
        "exec:pm clear com.a.b\nreboot",
        "exec:pm clear -a",
        "exec:pm  clear com.a.b",
        "exec:pm clear com.a.b ",
        "exec:PM clear com.a.b",
        "exec:wm size 1080x2400;reboot",
        "exec:wm size 0x0",
        "exec:wm size 00001080x2400",
        "exec:wm size 1080x2400 ",
        "exec:wm user-rotation lock 4",
        "exec:wm user-rotation free",
        "exec:wm overscan 0,0,0,0",
        "exec:input text hello",
        "exec:input tap 1 1",
        "exec:input swipe 1 1 2 2 300",
        "exec:input keyevent 26",
        "exec:am start -a android.intent.action.VIEW -d http://a.b",
        "exec:am broadcast -a x",
        "exec:settings put global airplane_mode_on 1",
        "exec:svc power shutdown",
        "exec:svc wifi enable;id",
        "exec:getprop",
        "exec:getprop ro.secret",
        "exec:getprop sys.boot_completed;id",
        "exec:cat /data/system/users/0.xml",
        "exec:run-as com.a.b id",
        "exec:su -c id",
        "exec:screencap -p",
        "exec:screencap > /sdcard/x.png",
        "exec:head -c 5 > /data/local/tmp/evil.sh",
        "exec:head -c 5 > /data/local/tmp/tc-uidump.jar; sh /data/local/tmp/tc-uidump.jar",
        "exec:head -c 5 >> /data/local/tmp/tc-uidump.jar",
        "exec:cmd package install -S 5 -r;id",
        "exec:cmd package install -S 5 -d",
        "exec:cmd package install -S 5 -r -g",
        "exec:cmd package install /sdcard/evil.apk",
        "exec:pm install /sdcard/evil.apk",
        "exec:CLASSPATH=/sdcard/evil.jar app_process / com.genymobile.scrcpy.Server 3.3",
        "exec:CLASSPATH=/data/local/tmp/scrcpy-server.jar app_process / com.evil.Main",
        "exec:CLASSPATH=/data/local/tmp/scrcpy-server.jar app_process / com.genymobile.scrcpy.Server 3.3 ;id",
        "exec:CLASSPATH=/data/local/tmp/scrcpy-server.jar app_process / com.genymobile.scrcpy.Server 3.3 $(id)",
        "exec:CLASSPATH=/data/local/tmp/scrcpy-server.jar app_process / com.genymobile.scrcpy.Server -h",
        "exec:CLASSPATH=/data/local/tmp/scrcpy-server.jar app_process /system/bin com.genymobile.scrcpy.Server 3.3",
        "exec:LD_PRELOAD=/x.so CLASSPATH=/data/local/tmp/scrcpy-server.jar app_process / com.genymobile.scrcpy.Server 3.3",
        "exec:sh -c 'IFS= read -r b; eval \"$b\"'",
        "exec:sh -c 'IFS= read -r b; u=$(printf %s \"$b\" | base64 -d) || exit 1; exec am start -a android.intent.action.VIEW -d \"$u\"' ; id",
        "",
        "exec:",
        "exec: ",
        "EXEC:screencap",
        "exec:screencap\0",
        "exec:screencap\n",
    ];
    for h in hostile {
        let out = raw(srv.addr(), h, b"");
        assert!(
            out.starts_with(b"FAIL") || out.is_empty(),
            "{h:?} -> {:?}",
            String::from_utf8_lossy(&out)
        );
    }
    dev.with(|s| assert!(s.ran.is_empty(), "the device ran {:?}", s.ran));
    assert!(srv.accepted().is_empty(), "{:?}", srv.accepted());
    assert!(srv.rejected().len() >= hostile.len() - 3);

    // The URL script with a hostile stdin line: the line is decoded and validated again on the
    // other side; a payload that is not a SafeUrl is not run.
    for line in [
        "cmVib290\n",
        "$(reboot)\n",
        "aHR0cHM6Ly9hLmIvJChyZWJvb3Qp\n",
        "aHR0cDovL2EuYi8-\n",
        "\n",
        "not base64\n",
    ] {
        let svc = AdbCmd::OpenUrl(SafeUrl::parse("https://a.b/").unwrap()).service();
        raw(srv.addr(), &svc, line.as_bytes());
    }
    dev.with(|s| assert!(s.urls.is_empty() && s.ran.is_empty(), "{:?}", s.ran));
}

#[test]
fn mutating_a_valid_service_with_any_metacharacter_never_gets_it_accepted() {
    let valid: Vec<String> = sendable()
        .iter()
        .filter(|c| !matches!(c, AdbCmd::OpenUrl(_)))
        .map(|c| c.service())
        .filter(|s| s.len() < 200)
        .collect();
    let meta = [
        ";", "&", "|", "`", "$(", "\n", "\r", "\0", "'", "\"", "\\", ">", "<", "*", "?", "(", ")",
        "{", "}", "#", "!", "~", "  ", "\t",
    ];
    let mut tried = 0usize;
    for v in &valid {
        for i in 0..=v.len() {
            if !v.is_char_boundary(i) {
                continue;
            }
            for m in meta {
                let mut s = v.clone();
                s.insert_str(i, m);
                tried += 1;
                // Two services contain quotes and metacharacters by design (the URL script and the
                // head redirection); inserting into them is also caught, by canonicality.
                match AdbCmd::parse_service(&s, b"") {
                    Err(_) => {}
                    Ok(cmd) => panic!("accepted a mutated service {s:?} as {cmd:?}"),
                }
            }
        }
    }
    assert!(tried > 5_000, "{tried}");
}

#[test]
fn single_character_edits_are_accepted_only_as_other_canonical_commands() {
    let base = sendable();
    let mut accepted_other = 0;
    for c in base.iter().take(200) {
        let v = c.service();
        if matches!(c, AdbCmd::OpenUrl(_)) {
            continue;
        }
        for i in 0..v.len() {
            if !v.is_char_boundary(i) || !v.is_char_boundary(i + 1) {
                continue;
            }
            for r in ['0', '7', 'z', ' ', ';', '-', '/', '.'] {
                let mut s = v.clone();
                s.replace_range(i..i + 1, &r.to_string());
                if let Ok(cmd) = AdbCmd::parse_service(&s, b"") {
                    // Whatever got through is itself a canonical rendering, so no byte of it is
                    // anything but vocabulary and validated values.
                    assert_eq!(cmd.service(), s);
                    let line = s.strip_prefix("exec:").unwrap();
                    if !matches!(cmd, AdbCmd::Push { .. }) && !matches!(cmd, AdbCmd::OpenUrl(_)) {
                        assert!(matches!(sh_words(line), Sh::Argv(_)), "{s}");
                    }
                    accepted_other += 1;
                }
            }
        }
    }
    assert!(accepted_other > 0);
}

// ---- together: the client end to end --------------------------------------------------------

#[test]
fn hostile_values_through_the_client_never_make_the_server_reject_or_run_anything_unintended() {
    let dev = SimpleAndroid::new((1080, 2400));
    let srv = FakeAdbServer::start(dev.clone()).unwrap();
    let client = AdbClient::new(ClientConfig::local(srv.addr()));
    let mut sent = 0;
    for c in sendable() {
        if matches!(c, AdbCmd::InstallStream { .. } | AdbCmd::Push { .. }) {
            continue;
        }
        client.run("emulator-5554", &c).unwrap();
        sent += 1;
    }
    assert!(sent > 20, "{sent}");
    assert!(srv.rejected().is_empty(), "{:?}", srv.rejected());
    // What the device ran is exactly what the client was asked to send.
    dev.with(|s| {
        assert_eq!(s.ran.len(), sent);
        for u in &s.urls {
            assert!(u.starts_with("http://") || u.starts_with("https://"));
        }
    });
}

// ---- a real shell ----------------------------------------------------------------------------

/// Runs every accepted rendering through the sandbox's real `/bin/sh -c`, as adbd does, with stub
/// programs that record their argument vector, and compares it with the intended one. (The device's
/// shell is Android's mksh; the sandbox's is whatever `/bin/sh` is. The words they split a line of
/// this shape into are the same, and none of the lines contains anything either treats specially.)
#[test]
fn a_real_shell_sees_exactly_the_intended_arguments() {
    if !std::path::Path::new("/bin/sh").exists()
        || !std::path::Path::new("/usr/bin/base64").exists()
            && !std::path::Path::new("/bin/base64").exists()
    {
        eprintln!("no /bin/sh or base64: skipped");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    for prog in [
        "pm",
        "wm",
        "svc",
        "settings",
        "getprop",
        "screencap",
        "uiautomator",
        "cmd",
        "app_process",
        "am",
    ] {
        let p = bin.join(prog);
        std::fs::write(
            &p,
            "#!/bin/sh\n{ printf '%s\\0' \"$(basename \"$0\")\" \"$@\"; printf 'CLASSPATH=%s\\0' \"$CLASSPATH\"; } >> \"$TC_OUT\"\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut checked = 0;
    for (n, c) in commands_from_accepted_values().into_iter().enumerate() {
        if matches!(c, AdbCmd::InstallStream { .. } | AdbCmd::Push { .. }) {
            continue;
        }
        let req = c.request();
        let line = req.service.strip_prefix("exec:").unwrap();
        let out = dir.path().join(format!("out{n}"));
        let mut child = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(line)
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .env("TC_OUT", &out)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        if let computer_mobile::adb::Stdin::Fixed(b) = &req.stdin {
            child.stdin.as_mut().unwrap().write_all(b).unwrap();
        }
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success(), "{line}");
        let got: Vec<String> = std::fs::read(&out)
            .unwrap()
            .split(|b| *b == 0)
            .filter(|w| !w.is_empty())
            .map(|w| String::from_utf8(w.to_vec()).unwrap())
            .collect();
        let expect: Vec<String> = match &c {
            AdbCmd::PmClear(p) => vec!["pm".into(), "clear".into(), p.as_str().into()],
            AdbCmd::WmSizeSet { w, h } => vec!["wm".into(), "size".into(), format!("{w}x{h}")],
            AdbCmd::UserRotationLock(r) => vec![
                "wm".into(),
                "user-rotation".into(),
                "lock".into(),
                r.quarter_turns().to_string(),
            ],
            AdbCmd::Svc { target, enable } => vec![
                "svc".into(),
                if *target == SvcTarget::Wifi {
                    "wifi"
                } else {
                    "data"
                }
                .into(),
                if *enable { "enable" } else { "disable" }.into(),
            ],
            AdbCmd::OpenUrl(u) => vec![
                "am".into(),
                "start".into(),
                "-a".into(),
                "android.intent.action.VIEW".into(),
                "-d".into(),
                u.as_str().into(),
            ],
            AdbCmd::AppProcess { class, args } => {
                let (cp, dir, cls) = match class {
                    AppClass::ScrcpyServer => (
                        "/data/local/tmp/scrcpy-server.jar",
                        "/",
                        "com.genymobile.scrcpy.Server",
                    ),
                    AppClass::TreeDump => (
                        "/data/local/tmp/tc-uidump.jar:/system/framework/uiautomator.jar",
                        "/system/bin",
                        "dev.tapflow.uidump.TreeDump",
                    ),
                };
                let mut v = vec!["app_process".to_string(), dir.into(), cls.into()];
                v.extend(args.iter().map(|a| a.as_str().to_string()));
                v.push(format!("CLASSPATH={cp}"));
                v
            }
            other => panic!("unexpected {other:?}"),
        };
        // `am start` is printed with "start" before its flags by the stub; the others print
        // the program name first. The CLASSPATH marker is appended by the stub to every record.
        let mut expect = expect;
        if !matches!(c, AdbCmd::AppProcess { .. }) {
            expect.push("CLASSPATH=".to_string());
        }
        assert_eq!(got, expect, "{line}");
        checked += 1;
    }
    assert!(checked > 100, "{checked}");
}

#[test]
fn app_process_accepts_only_the_pinned_scrcpy_options_and_the_fixed_dump_file() {
    let arg = |s: &str| SafeArg::new(s).unwrap();
    let scrcpy = |a: &[&str]| AdbCmd::AppProcess {
        class: AppClass::ScrcpyServer,
        args: a.iter().map(|x| arg(x)).collect(),
    };
    let tree = |a: &[&str]| AdbCmd::AppProcess {
        class: AppClass::TreeDump,
        args: a.iter().map(|x| arg(x)).collect(),
    };
    assert!(scrcpy(&["3.3", "scid=0a1b2c3d", "video=true"])
        .check()
        .is_ok());
    for bad in [
        vec![],
        vec!["3.2"],
        vec!["3.3", "push_target=/sdcard"],
        vec!["3.3", "video_source=camera"],
        vec!["3.3", "new_display=1080x1920"],
        vec!["3.3", "start_app=com.evil"],
        vec!["3.3", "video_codec_options=x=y"],
        vec!["3.3", "scid="],
        vec!["3.3", "scid=0A1B"],
        vec!["3.3", "scid"],
        vec!["scid=1", "3.3"],
    ] {
        assert!(scrcpy(&bad).check().is_err(), "{bad:?}");
    }
    assert!(tree(&[computer_mobile::adb::DUMP_FILE, "1000"])
        .check()
        .is_ok());
    for bad in [
        vec!["/dev/tty", "1000"],
        vec!["/sdcard/x.xml", "1000"],
        vec![computer_mobile::adb::DUMP_FILE],
        vec![computer_mobile::adb::DUMP_FILE, "1e9"],
        vec![computer_mobile::adb::DUMP_FILE, "1000", "x"],
        vec![computer_mobile::adb::DUMP_FILE, "123456"],
    ] {
        assert!(tree(&bad).check().is_err(), "{bad:?}");
    }
    // The strict parser applies the same check to whatever arrives.
    for bad in [
        "exec:CLASSPATH=/data/local/tmp/scrcpy-server.jar app_process / com.genymobile.scrcpy.Server 3.3 push_target=/sdcard",
        "exec:CLASSPATH=/data/local/tmp/tc-uidump.jar:/system/framework/uiautomator.jar app_process /system/bin dev.tapflow.uidump.TreeDump /sdcard/x 1000",
    ] {
        assert!(AdbCmd::parse_service(bad, b"").is_err(), "{bad}");
    }
}
