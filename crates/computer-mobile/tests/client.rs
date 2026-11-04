#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The client against the strict fake server: every command in the vocabulary works end to end,
//! and nothing the platform sends is ever rejected.

use computer_mobile::adb::fake::{FakeAdbServer, SimpleAndroid};
use computer_mobile::adb::{
    parse, AbstractSocket, AdbClient, AdbCmd, AdbError, AppClass, ClientConfig, PushTarget,
    SafeArg, SvcTarget,
};
use computer_mobile::{PackageName, Rotation, SafeUrl};
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

fn rig() -> (Arc<SimpleAndroid>, FakeAdbServer, AdbClient) {
    let dev = SimpleAndroid::new((108, 240));
    let srv = FakeAdbServer::start(dev.clone()).unwrap();
    let client = AdbClient::new(ClientConfig::local(srv.addr()));
    (dev, srv, client)
}

const SERIAL: &str = "emulator-5554";

#[test]
fn the_server_version_is_read() {
    let (_d, _s, c) = rig();
    assert_eq!(c.server_version().unwrap(), 0x29);
}

#[test]
fn reads_parse_into_typed_values() {
    let (d, s, c) = rig();
    assert!(parse::boot_completed(&c.run(SERIAL, &AdbCmd::BootCompleted).unwrap()).unwrap());
    assert_eq!(
        parse::wm_size(&c.run(SERIAL, &AdbCmd::WmSizeGet).unwrap()).unwrap(),
        (108, 240)
    );
    assert_eq!(
        parse::wm_density(&c.run(SERIAL, &AdbCmd::WmDensityGet).unwrap()).unwrap(),
        420
    );
    // Rotation: set, read back, and the screencap header follows the rotated display.
    c.run(SERIAL, &AdbCmd::UserRotationLock(Rotation::new(1).unwrap()))
        .unwrap();
    assert_eq!(
        parse::user_rotation(&c.run(SERIAL, &AdbCmd::UserRotationGet).unwrap())
            .unwrap()
            .quarter_turns(),
        1
    );
    let f = parse::screencap(&c.run(SERIAL, &AdbCmd::Screencap).unwrap()).unwrap();
    assert_eq!((f.width, f.height), (240, 108));
    assert_eq!(f.bgrx.len(), 240 * 108 * 4);
    // The ramp: pixel (5, 7) was written R=5, G=7, B=60 and arrives as B, G, R.
    let o = (7 * 240 + 5) * 4;
    assert_eq!(&f.bgrx[o..o + 4], &[60, 7, 5, 0]);
    assert!(s.rejected().is_empty(), "{:?}", s.rejected());
    d.with(|st| assert_eq!(st.ran.len(), 6));
}

#[test]
fn network_toggles_read_back() {
    let (_d, s, c) = rig();
    c.run(
        SERIAL,
        &AdbCmd::Svc {
            target: SvcTarget::Wifi,
            enable: false,
        },
    )
    .unwrap();
    c.run(
        SERIAL,
        &AdbCmd::Svc {
            target: SvcTarget::Data,
            enable: false,
        },
    )
    .unwrap();
    assert!(!parse::wifi_enabled(&c.run(SERIAL, &AdbCmd::WifiStatus).unwrap()).unwrap());
    assert!(!parse::mobile_data_enabled(&c.run(SERIAL, &AdbCmd::MobileDataGet).unwrap()).unwrap());
    assert!(s.rejected().is_empty());
}

#[test]
fn a_url_travels_as_base64_on_stdin_and_arrives_intact() {
    let (d, s, c) = rig();
    let url = SafeUrl::parse("https://shop.example.com/cart?session=abc&u=1,2#top").unwrap();
    c.run(SERIAL, &AdbCmd::OpenUrl(url.clone())).unwrap();
    d.with(|st| assert_eq!(st.urls, vec![url.as_str().to_string()]));
    let svc = s.accepted().pop().unwrap();
    assert!(
        !svc.contains("shop.example.com") && !svc.contains("session"),
        "{svc}"
    );
    assert!(s.rejected().is_empty());
}

#[test]
fn installs_and_pushes_stream_exact_bytes_whatever_they_contain() {
    let (d, s, c) = rig();
    let mut apk = b"PK\x03\x04; rm -rf / && $(reboot) `id`\n".to_vec();
    apk.extend((0..200_000u32).map(|i| (i % 251) as u8));
    c.run_with(
        SERIAL,
        &AdbCmd::InstallStream {
            size: apk.len() as u64,
        },
        Some(&mut Cursor::new(apk.clone())),
    )
    .unwrap();
    d.with(|st| assert_eq!(st.installs, vec![apk.len()]));
    let jar = vec![7u8; 4096];
    c.run_with(
        SERIAL,
        &AdbCmd::Push {
            target: PushTarget::UiDump,
            size: 4096,
        },
        Some(&mut Cursor::new(jar.clone())),
    )
    .unwrap();
    d.with(|st| assert_eq!(st.pushed, vec![(PushTarget::UiDump, jar)]));
    // A stream shorter than promised is an error, not a half-written file.
    let r = c.run_with(
        SERIAL,
        &AdbCmd::InstallStream { size: 100 },
        Some(&mut Cursor::new(vec![0u8; 10])),
    );
    assert!(matches!(r, Err(AdbError::ShortStdin)), "{r:?}");
    assert!(c.run(SERIAL, &AdbCmd::InstallStream { size: 100 }).is_err());
    assert!(s.rejected().is_empty());
}

#[test]
fn app_process_runs_only_the_known_jars_with_safe_arguments() {
    let (d, s, c) = rig();
    let args: Vec<SafeArg> = ["3.3", "scid=0a1b2c3d", "audio=false"]
        .iter()
        .map(|a| SafeArg::new(a).unwrap())
        .collect();
    c.run(
        SERIAL,
        &AdbCmd::AppProcess {
            class: AppClass::ScrcpyServer,
            args,
        },
    )
    .unwrap();
    d.with(|st| st.dump_output = "<hierarchy/>".into());
    c.run(
        SERIAL,
        &AdbCmd::AppProcess {
            class: AppClass::TreeDump,
            args: vec![
                SafeArg::new(computer_mobile::adb::DUMP_FILE).unwrap(),
                SafeArg::new("1000").unwrap(),
            ],
        },
    )
    .unwrap();
    assert!(s.rejected().is_empty());
    let acc = s.accepted();
    assert_eq!(acc[0], "exec:CLASSPATH=/data/local/tmp/scrcpy-server.jar app_process / com.genymobile.scrcpy.Server 3.3 scid=0a1b2c3d audio=false");
    assert!(acc[1].starts_with("exec:CLASSPATH=/data/local/tmp/tc-uidump.jar:/system/framework/uiautomator.jar app_process /system/bin dev.tapflow.uidump.TreeDump"));
}

#[test]
fn package_commands_use_the_validated_name() {
    let (_d, s, c) = rig();
    c.run(
        SERIAL,
        &AdbCmd::PmClear(PackageName::parse("com.example.app").unwrap()),
    )
    .unwrap();
    assert_eq!(s.accepted(), vec!["exec:pm clear com.example.app"]);
}

#[test]
fn bad_serials_and_out_of_range_commands_are_refused_before_the_wire() {
    let (_d, s, c) = rig();
    for bad in [
        "",
        "-x",
        "a b",
        "a;b",
        "emulator-5554\nreboot",
        &"a".repeat(65),
        "é",
        "a/b",
    ] {
        assert!(
            matches!(c.run(bad, &AdbCmd::BootCompleted), Err(AdbError::BadSerial)),
            "{bad:?}"
        );
    }
    assert!(matches!(
        c.run(SERIAL, &AdbCmd::WmSizeSet { w: 1, h: 1 }),
        Err(AdbError::Rejected(_))
    ));
    assert!(matches!(
        c.run("emulator-9999", &AdbCmd::BootCompleted),
        Err(AdbError::Fail(_))
    ));
    assert!(s.accepted().is_empty());
}

#[test]
fn an_abstract_socket_is_reached_through_the_transport() {
    let (d, s, c) = rig();
    d.on_socket("scrcpy_0a1b2c3d", |mut st| {
        let _ = st.write_all(b"hello from the device");
        let mut b = [0u8; 4];
        if st.read_exact(&mut b).is_ok() {
            let _ = st.write_all(&b);
        }
    });
    let mut sock = c
        .open_abstract(SERIAL, AbstractSocket::Scrcpy(0x0a1b2c3d))
        .unwrap();
    let mut greet = [0u8; 21];
    sock.read_exact(&mut greet).unwrap();
    assert_eq!(&greet, b"hello from the device");
    sock.write_all(b"ping").unwrap();
    let mut echo = [0u8; 4];
    sock.read_exact(&mut echo).unwrap();
    assert_eq!(&echo, b"ping");
    // An unknown socket is refused.
    assert!(c.open_abstract(SERIAL, AbstractSocket::Scrcpy(1)).is_err());
    assert_eq!(s.accepted(), vec!["localabstract:scrcpy_0a1b2c3d"]);
}

#[test]
fn output_is_capped() {
    let dev = SimpleAndroid::new((1080, 2400));
    let srv = FakeAdbServer::start(dev.clone()).unwrap();
    let mut cfg = ClientConfig::local(srv.addr());
    cfg.max_output = 1000;
    let c = AdbClient::new(cfg);
    assert!(matches!(
        c.run(SERIAL, &AdbCmd::Screencap),
        Err(AdbError::TooLarge)
    ));
}
