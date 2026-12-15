//! Pruebas del ejecutable completo. Ninguna cambia el sistema.
use std::io::Write;
use std::process::{Command, Output, Stdio};

fn winlite(args: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_winlite-cli"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn phases_lists_all_seven() {
    let o = winlite(&["phases"], "");
    assert!(o.status.success());
    assert_eq!(text(&o).lines().count(), 7);
}

#[test]
fn invalid_phase_fails_before_doing_anything() {
    for cmd in ["apply", "audit"] {
        let o = winlite(&[cmd, "--phase", "4,9"], "");
        assert!(!o.status.success());
        assert!(text(&o).contains("fase invalida: 9"));
        assert!(!text(&o).contains("====="));
    }
}

#[test]
fn missing_backup_and_profile_report_errors() {
    let o = winlite(&["revert", "no-existe.json"], "");
    assert!(!o.status.success());
    assert!(text(&o).contains("ERROR: no se pudo leer no-existe.json"));
    let o = winlite(&["--profile", "no-existe.toml", "audit"], "");
    assert!(!o.status.success());
    assert!(text(&o).contains("no-existe.toml"));
}

#[cfg(windows)]
#[test]
fn audit_of_every_phase_succeeds() {
    for profile in ["default", "nitro5"] {
        let o = winlite(&["--profile", profile, "audit"], "");
        let t = text(&o);
        assert!(o.status.success(), "{t}");
        for n in 1..=7 {
            assert!(t.contains(&format!("===== FASE {n}:")), "{t}");
        }
        assert!(!t.contains("FALLO"), "{t}");
    }
}

#[cfg(windows)]
#[test]
fn double_click_flow_answering_no_changes_nothing() {
    let o = winlite(&["interactive"], "n\n\n");
    let t = text(&o);
    assert!(o.status.success(), "{t}");
    assert!(t.contains("No se aplico nada."), "{t}");
    assert!(t.contains("Presiona Enter para salir"), "{t}");
}
