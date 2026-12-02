// SPDX-License-Identifier: GPL-3.0-or-later
//! Shell handoff tests: fake compositor, fake rootd and a fake session child.

use super::*;
use crate::test_support::{fake_rootd, fake_rootd_calls};
use bdroid_proto::{DisplayMode, InstanceDeleteParams, InstanceState, RuntimeSection, WindowScale};
use std::os::unix::fs::PermissionsExt;
use std::sync::Mutex;
use std::sync::atomic::Ordering;

fn config() -> InstanceConfig {
    let mut cfg = bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
    cfg.display.scale = WindowScale::Fit;
    cfg.waydroid.width = Some(1600);
    cfg.waydroid.height = Some(900);
    cfg.waydroid.refresh_hz = Some(120);
    cfg
}

/// `executable` runs every script once with `--warm-up` to get past ETXTBSY. The guard makes
/// that run a no-op, so it cannot write a capture file or bind a socket.
const WARM_UP: &str = "import sys\nif \"--warm-up\" in sys.argv:\n    sys.exit(0)\n";

fn executable(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    // Another test may fork while the script is being written; the child inherits the
    // write fd and exec then fails with ETXTBSY until it execs. Warm the script up with a
    // retry so the real start below is deterministic.
    for _ in 0..100 {
        match Command::new(path).arg("--warm-up").output() {
            Ok(_) => return,
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("cannot execute {}: {error}", path.display()),
        }
    }
    panic!("{} stayed busy", path.display());
}

/// A compositor that records its arguments and environment, then binds a real socket.
fn fake_shell(dir: &Path, capture: &Path) -> PathBuf {
    let path = dir.join("fake-shell");
    let capture = capture.display();
    executable(
        &path,
        &format!(
            r#"#!/usr/bin/python3
{WARM_UP}import os, socket, sys, time
with open("{capture}.args", "w") as out:
    out.write("\n".join(sys.argv[1:]) + "\n")
with open("{capture}.runtime", "w") as out:
    out.write(os.environ.get("XDG_RUNTIME_DIR", "") + "\n")
args = sys.argv[1:]
name = args[args.index("--socket") + 1]
sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
sock.bind(os.path.join(os.environ["XDG_RUNTIME_DIR"], name))
sock.listen(1)
time.sleep(30)
"#
        ),
    );
    path
}

/// A compositor that binds its socket, then exits on its own like a closed window.
fn exiting_shell(dir: &Path, delay: f64) -> PathBuf {
    let path = dir.join("exiting-shell");
    executable(
        &path,
        &format!(
            r#"#!/usr/bin/python3
{WARM_UP}import os, socket, sys, time
args = sys.argv[1:]
name = args[args.index("--socket") + 1]
sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
sock.bind(os.path.join(os.environ["XDG_RUNTIME_DIR"], name))
sock.listen(1)
time.sleep({delay})
"#
        ),
    );
    path
}

fn fake_python(dir: &Path, capture: &Path) -> PathBuf {
    let path = dir.join("fake-python");
    let capture = capture.display();
    executable(
        &path,
        &format!(
            r#"#!/usr/bin/python3
{WARM_UP}import os, sys
runtime = os.environ.get("XDG_RUNTIME_DIR", "")
name = os.environ.get("WAYLAND_DISPLAY", "")
path = os.path.join(runtime, name)
with open("{capture}.session", "w") as out:
    out.write("XDG_RUNTIME_DIR=" + runtime + "\n")
    out.write("WAYLAND_DISPLAY=" + name + "\n")
    out.write("socket=" + str(os.path.exists(path)) + "\n")
sys.exit(0 if os.path.exists(path) else 9)
"#
        ),
    );
    path
}

/// The session is a background child: `start_session` returns once the container reports
/// Running, so its capture file can still be a moment away. Bounded, so a session command
/// that never runs still fails the test.
fn read_session_capture(capture: &Path) -> String {
    let path = format!("{}.session", capture.display());
    for _ in 0..100 {
        if let Ok(text) = fs::read_to_string(&path) {
            return text;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("no {path} after 5s");
}

fn with_shell(dir: &Path) -> Server {
    let runtime = dir.join("runtime");
    fs::create_dir_all(&runtime).unwrap();
    Server::with_root_home(
        dir.join("home"),
        dir.join("root"),
        dir.join("run/bdroidd.sock"),
        dir.join("run/rootd.sock"),
    )
    .with_config_path(dir.join("config.toml"))
    .with_shell_bin(fake_shell(dir, &dir.join("capture")))
    .with_shell_runtime(runtime)
}

#[test]
fn a_sidebar_default_and_host_keys_come_from_the_user_config() {
    let dir = tempfile::tempdir().unwrap();
    let mut user = bdroid_core::load_user_config(&dir.path().join("config.toml")).unwrap();
    user.sidebar = false;
    user.key_sidebar = "F9".to_owned();
    user.key_fullscreen = "F12".to_owned();
    user.panel_position = bdroid_core::PanelPosition::Left;
    bdroid_core::save_user_config(&dir.path().join("config.toml"), &user).unwrap();

    let server = with_shell(dir.path());
    server.start_shell("gaming", &config()).unwrap();

    let args = fs::read_to_string(dir.path().join("capture.args")).unwrap();
    assert!(args.lines().any(|line| line == "--no-sidebar"), "{args}");
    assert!(args.contains("--key-sidebar\nF9\n"), "{args}");
    assert!(args.contains("--key-fullscreen\nF12\n"), "{args}");
    assert!(args.contains("--panel-position\nleft\n"), "{args}");
    server.stop_shell("gaming");
}

#[test]
fn start_shell_binds_the_socket_and_passes_the_instance_display() {
    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path());
    let socket = server.start_shell("gaming", &config()).unwrap();
    assert_eq!(socket, "bdroid-gaming");
    assert!(is_socket(&server.shell_socket_path("gaming")));

    let args = fs::read_to_string(dir.path().join("capture.args")).unwrap();
    for expected in [
        "--socket",
        "bdroid-gaming",
        "--width",
        "1600",
        "--height",
        "900",
        "--refresh",
        "120",
        "--scale",
        "fit",
        "blackdroid (gaming)",
        "--key-sidebar",
        "F10",
        "--key-fullscreen",
        "F11",
        "--panel-position",
        "right",
    ] {
        assert!(
            args.lines().any(|line| line == expected),
            "{expected}: {args}"
        );
    }
    let runtime = fs::read_to_string(dir.path().join("capture.runtime")).unwrap();
    assert_eq!(runtime.trim(), server.shell_runtime.display().to_string());
    server.stop_shell("gaming");
}

#[test]
fn a_headless_shell_gets_no_host_input_or_foreground_monitor() {
    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path());
    let mut cfg = config();
    cfg.display.mode = DisplayMode::Headless;

    server.start_shell("gaming", &cfg).unwrap();

    let args = fs::read_to_string(dir.path().join("capture.args")).unwrap();
    assert!(args.lines().any(|line| line == "--headless"), "{args}");
    for absent in ["--pointer-socket", "--foreground", "--keymap", "--profiles"] {
        assert!(!args.lines().any(|line| line == absent), "{absent}: {args}");
    }
    assert!(server.foreground_monitors.lock().unwrap().is_empty());
    server.stop_shell("gaming");
}

#[test]
fn an_existing_keymap_profile_is_passed_to_the_shell() {
    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path());
    let keymaps = dir.path().join("keymaps");
    fs::create_dir_all(&keymaps).unwrap();
    let profile = keymaps.join("gaming.json");
    fs::write(
        &profile,
        r#"{"version": "0.0.1", "original_size": {"width": 1280, "height": 720},
            "mappings": []}"#,
    )
    .unwrap();

    server.start_shell("gaming", &config()).unwrap();

    let args = fs::read_to_string(dir.path().join("capture.args")).unwrap();
    assert!(args.lines().any(|line| line == "--keymap"), "{args}");
    assert!(
        args.lines()
            .any(|line| line == profile.display().to_string()),
        "{args}"
    );
    server.stop_shell("gaming");
}

const EMPTY_PROFILE: &str = r#"{"version": "0.0.1", "original_size": {"width": 1280, "height": 720},
    "mappings": []}"#;

#[test]
fn per_app_profiles_and_the_foreground_file_are_passed_to_the_shell() {
    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path());
    let keymaps = dir.path().join("keymaps");
    fs::create_dir_all(keymaps.join("gaming")).unwrap();
    fs::write(keymaps.join("gaming.json"), EMPTY_PROFILE).unwrap();
    fs::write(keymaps.join("gaming/com.example.game.json"), EMPTY_PROFILE).unwrap();

    server.start_shell("gaming", &config()).unwrap();

    let args = fs::read_to_string(dir.path().join("capture.args")).unwrap();
    let profiles = keymaps.join("gaming").display().to_string();
    let foreground = server.foreground_path("gaming").display().to_string();
    for expected in [
        "--profiles",
        profiles.as_str(),
        "--foreground",
        foreground.as_str(),
    ] {
        assert!(
            args.lines().any(|line| line == expected),
            "{expected}: {args}"
        );
    }
    server.stop_shell("gaming");
}

#[test]
fn a_per_app_directory_without_a_fallback_still_starts_the_shell() {
    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path());
    let profiles = dir.path().join("keymaps/gaming");
    fs::create_dir_all(&profiles).unwrap();
    fs::write(profiles.join("com.example.game.json"), EMPTY_PROFILE).unwrap();

    server.start_shell("gaming", &config()).unwrap();

    let args = fs::read_to_string(dir.path().join("capture.args")).unwrap();
    assert!(args.lines().any(|line| line == "--profiles"), "{args}");
    // The fallback file may not exist yet; the shell still needs its path so the
    // editor can create it.
    assert!(args.lines().any(|line| line == "--keymap"), "{args}");
    assert!(!dir.path().join("keymaps/gaming.json").exists());
    server.stop_shell("gaming");
}

#[test]
fn a_broken_per_app_profile_does_not_block_the_shell() {
    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path());
    let keymaps = dir.path().join("keymaps");
    fs::create_dir_all(keymaps.join("gaming")).unwrap();
    fs::write(keymaps.join("gaming.json"), EMPTY_PROFILE).unwrap();
    fs::write(keymaps.join("gaming/com.example.game.json"), "not json").unwrap();

    server.start_shell("gaming", &config()).unwrap();

    assert!(is_socket(&server.shell_socket_path("gaming")));
    server.stop_shell("gaming");
}

#[test]
fn no_foreground_monitor_starts_without_adb() {
    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path());
    server.start_shell("gaming", &config()).unwrap();

    assert!(server.foreground_monitors.lock().unwrap().is_empty());
    assert!(!server.foreground_path("gaming").exists());
    server.stop_shell("gaming");
}

#[test]
fn the_foreground_monitor_publishes_the_ime_marker() {
    let dir = tempfile::tempdir().unwrap();
    let adb = dir.path().join("adb");
    executable(
        &adb,
        r#"#!/bin/sh
case "$*" in
  *"dumpsys activity activities"*)
    echo '  topResumedActivity=ActivityRecord{1a2b u0 com.example.game/.MainActivity t42}'
    ;;
  *"dumpsys input_method"*)
    printf '%s\n' \
      '  mInputStarted=true mInputViewStarted=true mCandidatesViewStarted=false' \
      '  mCurFocusedWindow=Window{1a2b u0 com.example.game/MainActivity}' \
      '  mServedInputConnection=RemoteInputConnectionImpl{connection=editor}'
    ;;
esac
"#,
    );
    let server = with_shell(dir.path())
        .with_adb_bin(adb)
        .with_lease_dir(dir.path().join("leases"));
    let instances = dir.path().join("root/instances/gaming");
    fs::create_dir_all(&instances).unwrap();
    let instance = bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
    fs::write(
        instances.join("instance.toml"),
        toml::to_string(&instance).unwrap(),
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("home/adb")).unwrap();
    fs::write(dir.path().join("home/adb/gaming.port"), "5555\n").unwrap();
    fs::create_dir_all(dir.path().join("leases")).unwrap();
    fs::write(
        dir.path().join("leases/dnsmasq.waydroid-gaming.leases"),
        "0 02:00:00:00:00:01 192.168.245.50 gaming *\n",
    )
    .unwrap();

    server.start_shell("gaming", &config()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let foreground = fs::read_to_string(server.foreground_path("gaming")).unwrap_or_default();
        let ime = fs::read_to_string(server.ime_path("gaming")).unwrap_or_default();
        if foreground.trim() == "com.example.game" && ime.trim() == "1" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "markers not written: {foreground:?} {ime:?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }

    server.stop_foreground_monitor("gaming");
    assert!(!server.foreground_path("gaming").exists());
    assert!(!server.ime_path("gaming").exists());
    server.stop_shell("gaming");
}

#[test]
fn a_broken_keymap_is_rejected_before_the_shell_starts() {
    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path());
    let keymaps = dir.path().join("keymaps");
    fs::create_dir_all(&keymaps).unwrap();
    fs::write(keymaps.join("gaming.json"), "not json").unwrap();

    let error = server.start_shell("gaming", &config()).unwrap_err();

    assert_eq!(error.data.kind, ErrorKind::Precondition);
    assert!(error.message.contains("keymap"), "{error:?}");
    assert!(!is_socket(&server.shell_socket_path("gaming")));
    assert!(server.shells.lock().unwrap().is_empty());
}

#[test]
fn a_shell_that_exits_before_the_socket_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("runtime");
    fs::create_dir_all(&runtime).unwrap();
    let shell = dir.path().join("broken-shell");
    executable(&shell, "#!/bin/sh\nexit 3\n");
    let (server, _temp) = crate::test_support::server();
    let server = server
        .with_shell_bin(shell)
        .with_shell_runtime(runtime.clone());
    let error = server.start_shell("gaming", &config()).unwrap_err();
    assert_eq!(error.data.kind, ErrorKind::StartFailed);
    assert!(error.message.contains("exited"), "{error:?}");
    assert!(!is_socket(&runtime.join("bdroid-gaming")));
    assert!(server.shells.lock().unwrap().is_empty());
}

#[test]
fn stop_shell_kills_the_process_and_removes_its_files() {
    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path());
    server.start_shell("gaming", &config()).unwrap();
    let pid: u32 = fs::read_to_string(server.shell_pid_path("gaming"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let socket = server.shell_socket_path("gaming");

    server.stop_shell("gaming");

    assert!(!socket.exists());
    assert!(!Path::new(&format!("/proc/{pid}")).exists());
    assert!(server.shells.lock().unwrap().is_empty());
}

#[test]
fn a_shell_that_exits_on_its_own_stops_the_instance() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("runtime");
    fs::create_dir_all(&runtime).unwrap();
    let (server, _temp) = crate::test_support::server();
    let server = server
        .with_shell_bin(exiting_shell(dir.path(), 0.2))
        .with_shell_runtime(runtime);
    fs::create_dir_all(server.rootd_socket().parent().unwrap()).unwrap();
    let calls = std::sync::Arc::new(Mutex::new(Vec::new()));
    let (stop, handle) = fake_rootd_calls(
        server.rootd_socket(),
        server.root_home(),
        std::sync::Arc::clone(&calls),
    );

    server.start_shell("gaming", &config()).unwrap();
    let socket = server.shell_socket_path("gaming");
    let pid = server.shell_pid_path("gaming");

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && server.state("gaming") != Some(InstanceState::Stopped) {
        std::thread::sleep(Duration::from_millis(50));
    }

    assert_eq!(server.state("gaming"), Some(InstanceState::Stopped));
    let calls = calls.lock().unwrap();
    assert!(
        calls.iter().any(|method| method == "container.stop"),
        "{calls:?}"
    );
    assert!(!socket.exists());
    assert!(!pid.exists());
    assert!(server.shells.lock().unwrap().is_empty());
    drop(calls);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
}

#[test]
fn stopping_the_shell_does_not_stop_the_instance() {
    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path());
    fs::create_dir_all(server.rootd_socket().parent().unwrap()).unwrap();
    let calls = std::sync::Arc::new(Mutex::new(Vec::new()));
    let (stop, handle) = fake_rootd_calls(
        server.rootd_socket(),
        server.root_home(),
        std::sync::Arc::clone(&calls),
    );
    server.start_shell("gaming", &config()).unwrap();

    server.stop_shell("gaming");
    std::thread::sleep(Duration::from_millis(600));

    let calls = calls.lock().unwrap();
    assert!(
        !calls.iter().any(|method| method == "container.stop"),
        "{calls:?}"
    );
    drop(calls);
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
}

#[test]
fn container_stop_stops_the_shell() {
    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path());
    fs::create_dir_all(server.rootd_socket().parent().unwrap()).unwrap();
    let (stop, handle) = fake_rootd(server.rootd_socket(), server.root_home());
    server.start_shell("gaming", &config()).unwrap();
    let socket = server.shell_socket_path("gaming");

    let result = server.container_op("gaming", false).unwrap();

    assert_eq!(result.state, "stopped");
    assert!(!socket.exists());
    assert!(server.shells.lock().unwrap().is_empty());
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
}

#[test]
fn delete_stops_the_shell() {
    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path());
    fs::create_dir_all(server.rootd_socket().parent().unwrap()).unwrap();
    let (stop, handle) = fake_rootd(server.rootd_socket(), server.root_home());
    server.start_shell("gaming", &config()).unwrap();
    let socket = server.shell_socket_path("gaming");

    server
        .delete_instance(InstanceDeleteParams {
            name: "gaming".to_owned(),
            force: false,
        })
        .unwrap();

    assert!(!socket.exists());
    assert!(server.shells.lock().unwrap().is_empty());
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
}

#[test]
fn the_session_inherits_the_shell_display() {
    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path());
    let runtime = RuntimeSection {
        python: "/usr/bin/python3".to_owned(),
        waydroid: "/waydroid.py".to_owned(),
    };
    let command = server.session_command(&runtime, "gaming", Some("bdroid-gaming"));
    let env: std::collections::HashMap<_, _> = command
        .get_envs()
        .map(|(key, value)| (key.to_owned(), value.map(|value| value.to_owned())))
        .collect();
    assert_eq!(
        env.get(std::ffi::OsStr::new("WAYLAND_DISPLAY")),
        Some(&Some("bdroid-gaming".into()))
    );
    assert_eq!(
        env.get(std::ffi::OsStr::new("XDG_RUNTIME_DIR")),
        Some(&Some(server.shell_runtime.clone().into_os_string()))
    );

    let direct = server.session_command(&runtime, "gaming", None);
    assert!(
        direct
            .get_envs()
            .all(|(key, _)| key != std::ffi::OsStr::new("WAYLAND_DISPLAY"))
    );
}

#[test]
fn the_session_gets_the_clipboard_shim_and_the_host_display() {
    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path())
        .with_host_display(Some("wayland-host".into()), Some("/run/user/1000".into()));
    let runtime = RuntimeSection {
        python: "/usr/bin/python3".to_owned(),
        waydroid: "/waydroid.py".to_owned(),
    };
    let command = server.session_command(&runtime, "gaming", Some("bdroid-gaming"));
    let env: std::collections::HashMap<_, _> = command
        .get_envs()
        .map(|(key, value)| (key.to_owned(), value.map(|value| value.to_owned())))
        .collect();
    assert_eq!(
        env.get(std::ffi::OsStr::new("BDROID_HOST_WAYLAND_DISPLAY")),
        Some(&Some("wayland-host".into()))
    );
    assert_eq!(
        env.get(std::ffi::OsStr::new("BDROID_HOST_XDG_RUNTIME_DIR")),
        Some(&Some("/run/user/1000".into()))
    );
    let pythonpath = env
        .get(std::ffi::OsStr::new("PYTHONPATH"))
        .and_then(|value| value.as_ref())
        .expect("PYTHONPATH");
    assert!(std::env::split_paths(pythonpath).any(|path| path == server.home().join("python")));
    assert!(server.home().join("python/pyclip.py").is_file());
}

#[test]
fn session_start_creates_the_socket_before_the_guest_session() {
    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path());
    let capture = dir.path().join("capture");
    let python = fake_python(dir.path(), &capture);

    let instance = bdroid_core::instance_dir(server.root_home(), "gaming");
    fs::create_dir_all(&instance).unwrap();
    let mut cfg = config();
    cfg.runtime_id = None;
    cfg.runtime = Some(RuntimeSection {
        python: python.display().to_string(),
        waydroid: "/waydroid.py".to_owned(),
    });
    fs::write(
        instance.join(bdroid_core::INSTANCE_FILE),
        toml::to_string(&cfg).unwrap(),
    )
    .unwrap();

    fs::create_dir_all(server.rootd_socket().parent().unwrap()).unwrap();
    let (stop, handle) = fake_rootd(server.rootd_socket(), server.root_home());

    let result = server.start_session("gaming").unwrap();

    assert_eq!(result.id, "gaming");
    let session = read_session_capture(&capture);
    assert!(
        session.contains("WAYLAND_DISPLAY=bdroid-gaming"),
        "{session}"
    );
    assert!(session.contains("socket=True"), "{session}");
    assert!(is_socket(&server.shell_socket_path("gaming")));
    server.stop_shell("gaming");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
}

#[test]
fn session_on_a_running_guest_restarts_it_before_booting() {
    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path());
    let capture = dir.path().join("capture");
    let python = fake_python(dir.path(), &capture);

    let instance = bdroid_core::instance_dir(server.root_home(), "gaming");
    fs::create_dir_all(&instance).unwrap();
    let mut cfg = config();
    cfg.runtime_id = None;
    cfg.runtime = Some(RuntimeSection {
        python: python.display().to_string(),
        waydroid: "/waydroid.py".to_owned(),
    });
    fs::write(
        instance.join(bdroid_core::INSTANCE_FILE),
        toml::to_string(&cfg).unwrap(),
    )
    .unwrap();

    fs::create_dir_all(server.rootd_socket().parent().unwrap()).unwrap();
    let calls = std::sync::Arc::new(Mutex::new(Vec::new()));
    let (stop, handle) = fake_rootd_calls(
        server.rootd_socket(),
        server.root_home(),
        std::sync::Arc::clone(&calls),
    );

    // The fake rootd reports the container as running, so the session must stop
    // it before it starts a new shell and a new guest session.
    server.start_session("gaming").unwrap();

    let calls = calls.lock().unwrap();
    let stop_at = calls.iter().position(|method| method == "container.stop");
    let start_at = calls.iter().position(|method| method == "container.start");
    assert!(stop_at.is_some(), "{calls:?}");
    assert!(start_at.is_some(), "{calls:?}");
    assert!(stop_at < start_at, "{calls:?}");
    drop(calls);
    server.stop_shell("gaming");
    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
}

#[test]
fn window_open_asks_the_shell_and_marks_the_window_open() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;

    let dir = tempfile::tempdir().unwrap();
    let server = with_shell(dir.path());
    let name = "gaming";
    let instance = bdroid_core::instance_dir(server.root_home(), name);
    fs::create_dir_all(&instance).unwrap();
    fs::write(
        instance.join(bdroid_core::INSTANCE_FILE),
        toml::to_string(&config()).unwrap(),
    )
    .unwrap();
    fs::create_dir_all(server.rootd_socket().parent().unwrap()).unwrap();
    fs::create_dir_all(server.shell_dir()).unwrap();
    let (stop, handle) = fake_rootd(server.rootd_socket(), server.root_home());

    let listener = UnixListener::bind(server.shell_control_path(name)).unwrap();
    let shell = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut command = String::new();
        BufReader::new(stream.try_clone().unwrap())
            .read_line(&mut command)
            .unwrap();
        assert_eq!(command.trim(), "open");
        stream.write_all(b"window open\n").unwrap();
    });

    server.set_state(name, InstanceState::Running);
    server.set_window(name, WindowState::Detached);
    let result = server.open_window(name).unwrap();
    assert_eq!(result.state, "open");
    assert_eq!(server.window(name), Some(WindowState::Open));
    shell.join().unwrap();

    stop.store(true, Ordering::Relaxed);
    handle.join().unwrap();
}
