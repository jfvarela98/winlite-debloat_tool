//! Capa de acceso al sistema: registro, servicios, tareas, PowerShell.
//! Solo funciona de verdad en Windows; en otros sistemas hay stubs para poder compilar y probar la logica.
use crate::profile::RegValue;
use anyhow::{anyhow, Result};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

/// Los procesos hijos no deben abrir ventanas de consola (la interfaz grafica no tiene una).
#[cfg(windows)]
fn hidden(mut c: Command) -> Command {
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    c
}

#[cfg(not(windows))]
fn hidden(c: Command) -> Command {
    c
}

fn q(s: &str) -> String {
    s.replace('\'', "\'\'")
}

/// Ruta completa de una herramienta de Windows. Se usa en vez del nombre suelto para que un
/// archivo con el mismo nombre junto al .exe (p. ej. en Descargas) nunca se ejecute como administrador.
fn system_tool(name: &str) -> PathBuf {
    let Some(root) = std::env::var_os("SystemRoot") else {
        return PathBuf::from(name);
    };
    let sys32 = PathBuf::from(root).join("System32");
    if name.eq_ignore_ascii_case("powershell.exe") {
        sys32.join(r"WindowsPowerShell\v1.0").join(name)
    } else {
        sys32.join(name)
    }
}

/// Ejecuta un script de PowerShell y devuelve su salida estandar (UTF-8).
pub fn ps(script: &str) -> Result<String> {
    let full = format!(
        "[Console]::OutputEncoding=[Text.Encoding]::UTF8; $ProgressPreference='SilentlyContinue'; {}",
        script
    );
    // PSModulePath heredado de PowerShell 7 impide cargar modulos en Windows PowerShell.
    let out = hidden(Command::new(system_tool("powershell.exe")))
        .env_remove("PSModulePath")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &full,
        ])
        .output()
        .map_err(|e| anyhow!("no se pudo ejecutar powershell: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let o = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return Err(anyhow!("{}", if err.is_empty() { o } else { err }));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Ejecuta un programa y devuelve (exito, stdout).
pub fn run(cmd: &str, args: &[&str]) -> Result<(bool, String)> {
    let out = hidden(Command::new(system_tool(cmd)))
        .args(args)
        .output()
        .map_err(|e| anyhow!("{cmd}: {e}"))?;
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
    ))
}

// ---------- Registro (implementacion por plataforma) ----------

#[cfg(windows)]
mod imp {
    use super::*;
    use std::borrow::Cow;
    use winreg::enums::*;
    use winreg::{RegKey, RegValue as RawValue};

    fn root(hive: &str) -> Result<RegKey> {
        match hive.to_ascii_uppercase().as_str() {
            "HKLM" => Ok(RegKey::predef(HKEY_LOCAL_MACHINE)),
            "HKCU" => Ok(RegKey::predef(HKEY_CURRENT_USER)),
            h => Err(anyhow!("hive no soportado: {h}")),
        }
    }

    pub fn is_admin() -> bool {
        // fltmc solo funciona con privilegios de administrador.
        static ADMIN: OnceLock<bool> = OnceLock::new();
        *ADMIN.get_or_init(|| {
            hidden(Command::new(system_tool("fltmc.exe")))
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        })
    }

    pub fn reg_get(hive: &str, path: &str, name: &str) -> Option<RegValue> {
        let k = root(hive)
            .ok()?
            .open_subkey_with_flags(path, KEY_READ)
            .ok()?;
        let raw = k.get_raw_value(name).ok()?;
        match raw.vtype {
            RegType::REG_DWORD => {
                let b = &raw.bytes;
                if b.len() >= 4 {
                    Some(RegValue::Dword(u32::from_le_bytes([
                        b[0], b[1], b[2], b[3],
                    ])))
                } else {
                    None
                }
            }
            RegType::REG_SZ | RegType::REG_EXPAND_SZ => {
                k.get_value::<String, _>(name).ok().map(RegValue::Str)
            }
            _ => None,
        }
    }

    pub fn reg_set(hive: &str, path: &str, name: &str, val: &RegValue) -> Result<()> {
        let r = root(hive)?;
        let (k, _) = r.create_subkey_with_flags(path, KEY_WRITE)?;
        match val {
            RegValue::Dword(v) => k.set_value(name, v)?,
            RegValue::Str(s) => k.set_value(name, s)?,
        }
        Ok(())
    }

    pub fn reg_delete(hive: &str, path: &str, name: &str) -> Result<()> {
        let k = root(hive)?.open_subkey_with_flags(path, KEY_WRITE)?;
        k.delete_value(name)?;
        Ok(())
    }

    pub fn reg_names(hive: &str, path: &str) -> Vec<String> {
        let k = match root(hive).and_then(|r| {
            r.open_subkey_with_flags(path, KEY_READ)
                .map_err(|e| anyhow!(e))
        }) {
            Ok(k) => k,
            Err(_) => return vec![],
        };
        k.enum_values()
            .filter_map(|r| r.ok())
            .map(|(n, _)| n)
            .collect()
    }

    pub fn reg_get_bin(hive: &str, path: &str, name: &str) -> Option<Vec<u8>> {
        let k = root(hive)
            .ok()?
            .open_subkey_with_flags(path, KEY_READ)
            .ok()?;
        let raw = k.get_raw_value(name).ok()?;
        Some(raw.bytes.to_vec())
    }

    pub fn reg_set_bin(hive: &str, path: &str, name: &str, data: &[u8]) -> Result<()> {
        let r = root(hive)?;
        let (k, _) = r.create_subkey_with_flags(path, KEY_WRITE)?;
        let raw = RawValue {
            bytes: Cow::Owned(data.to_vec()),
            vtype: RegType::REG_BINARY,
        };
        k.set_raw_value(name, &raw)?;
        Ok(())
    }
}

#[cfg(not(windows))]
#[allow(dead_code, unused_variables)]
mod imp {
    use super::*;

    fn nw<T>() -> Result<T> {
        Err(anyhow!("esta operacion solo funciona en Windows"))
    }
    pub fn is_admin() -> bool {
        true
    }
    pub fn reg_get(hive: &str, path: &str, name: &str) -> Option<RegValue> {
        None
    }
    pub fn reg_set(hive: &str, path: &str, name: &str, val: &RegValue) -> Result<()> {
        nw()
    }
    pub fn reg_delete(hive: &str, path: &str, name: &str) -> Result<()> {
        nw()
    }
    pub fn reg_names(hive: &str, path: &str) -> Vec<String> {
        vec![]
    }
    pub fn reg_get_bin(hive: &str, path: &str, name: &str) -> Option<Vec<u8>> {
        None
    }
    pub fn reg_set_bin(hive: &str, path: &str, name: &str, data: &[u8]) -> Result<()> {
        nw()
    }
}

pub use imp::{is_admin, reg_delete, reg_get, reg_get_bin, reg_names, reg_set, reg_set_bin};

// ---------- Servicios ----------

/// Tipo de inicio del servicio (0 boot, 1 system, 2 auto, 3 manual, 4 deshabilitado). None si no existe.
pub fn service_start(name: &str) -> Option<u32> {
    let path = format!(r"SYSTEM\CurrentControlSet\Services\{}", name);
    match reg_get("HKLM", &path, "Start") {
        Some(RegValue::Dword(v)) => Some(v),
        _ => None,
    }
}

/// true si el servicio es "Automatico (inicio retrasado)".
pub fn service_delayed(name: &str) -> bool {
    let path = format!(r"SYSTEM\CurrentControlSet\Services\{}", name);
    reg_get("HKLM", &path, "DelayedAutostart") == Some(RegValue::Dword(1))
}

pub fn service_set_start(name: &str, start: u32, delayed: bool) -> Result<()> {
    let mode = match start {
        0 => "boot",
        1 => "system",
        2 if delayed => "delayed-auto",
        2 => "auto",
        3 => "demand",
        4 => "disabled",
        n => return Err(anyhow!("tipo de inicio invalido: {n}")),
    };
    let (ok, out) = run("sc.exe", &["config", name, "start=", mode])?;
    if !ok {
        return Err(anyhow!("sc config fallo: {}", out.trim()));
    }
    // Algunos servicios manuales tambien llevan la marca de inicio retrasado y sc no la repone.
    if delayed && start != 2 {
        let path = format!(r"SYSTEM\CurrentControlSet\Services\{}", name);
        reg_set("HKLM", &path, "DelayedAutostart", &RegValue::Dword(1))?;
    }
    Ok(())
}

pub fn service_disable(name: &str) -> Result<()> {
    let _ = run("sc.exe", &["stop", name]);
    service_set_start(name, 4, false)
}

// ---------- Tareas programadas ----------

/// Estado de varias tareas con una sola llamada a PowerShell. La clave es (ruta, nombre).
pub fn task_states(tasks: &[(String, String)]) -> HashMap<(String, String), String> {
    let mut map = HashMap::new();
    if tasks.is_empty() {
        return map;
    }
    let mut script = String::new();
    for (p, n) in tasks {
        script.push_str(&format!(
            "$t = Get-ScheduledTask -TaskPath '{}' -TaskName '{}' -ErrorAction SilentlyContinue; \
             if ($t) {{ '{}|{}|' + $t.State }}; ",
            q(p),
            q(n),
            q(p),
            q(n)
        ));
    }
    for l in ps(&script).unwrap_or_default().lines() {
        let mut it = l.trim().splitn(3, '|');
        if let (Some(p), Some(n), Some(st)) = (it.next(), it.next(), it.next()) {
            map.insert((p.to_string(), n.to_string()), st.to_string());
        }
    }
    map
}

pub fn task_state(path: &str, name: &str) -> Option<String> {
    task_states(&[(path.to_string(), name.to_string())])
        .remove(&(path.to_string(), name.to_string()))
}

pub fn task_set(path: &str, name: &str, enable: bool) -> Result<()> {
    let verb = if enable { "Enable" } else { "Disable" };
    ps(&format!(
        "{}-ScheduledTask -TaskPath '{}' -TaskName '{}' -ErrorAction Stop | Out-Null",
        verb,
        q(path),
        q(name)
    ))?;
    Ok(())
}

// ---------- Apps Appx ----------

/// Coincidencia con comodines `*` sin distinguir mayusculas.
pub fn wild_match(pattern: &str, text: &str) -> bool {
    let (p, t) = (pattern.to_lowercase(), text.to_lowercase());
    let parts: Vec<&str> = p.split('*').collect();
    if parts.len() == 1 {
        return p == t;
    }
    let mut rest = t.as_str();
    if !rest.starts_with(parts[0]) {
        return false;
    }
    rest = &rest[parts[0].len()..];
    for (i, part) in parts.iter().enumerate().skip(1) {
        if i == parts.len() - 1 {
            return rest.ends_with(part);
        }
        match rest.find(part) {
            Some(pos) => rest = &rest[pos + part.len()..],
            None => return false,
        }
    }
    true
}

/// Todos los paquetes Appx como (nombre, nombre completo), en una sola llamada.
/// `all_users` requiere administrador; sin el solo se ven los del usuario actual.
pub fn appx_list(all_users: bool) -> Result<Vec<(String, String)>> {
    let scope = if all_users { "-AllUsers " } else { "" };
    let out = ps(&format!(
        "Get-AppxPackage {}-ErrorAction Stop | ForEach-Object {{ $_.Name + '|' + $_.PackageFullName }}",
        scope
    ))?;
    Ok(out
        .lines()
        .filter_map(|l| {
            let (a, b) = l.trim().split_once('|')?;
            Some((a.to_string(), b.to_string()))
        })
        .collect())
}

/// Paquetes de `all` que coinciden con alguno de los patrones.
pub fn appx_match(all: &[(String, String)], patterns: &[String]) -> Vec<(String, String)> {
    all.iter()
        .filter(|(n, _)| patterns.iter().any(|p| wild_match(p, n)))
        .cloned()
        .collect()
}

pub fn appx_remove(full_name: &str) -> Result<()> {
    ps(&format!(
        "Remove-AppxPackage -Package '{}' -AllUsers -ErrorAction Stop",
        q(full_name)
    ))?;
    Ok(())
}

// ---------- Defender ----------

pub fn defender_exclusions() -> Result<Vec<String>> {
    let out = ps("(Get-MpPreference).ExclusionPath")?;
    if out.trim_start().starts_with("N/A") {
        return Err(anyhow!(
            "se necesita administrador para ver las exclusiones"
        ));
    }
    Ok(out
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect())
}

pub fn defender_add(path: &str) -> Result<()> {
    ps(&format!(
        "Add-MpPreference -ExclusionPath '{}' -ErrorAction Stop",
        q(path)
    ))?;
    Ok(())
}

pub fn defender_remove(path: &str) -> Result<()> {
    ps(&format!(
        "Remove-MpPreference -ExclusionPath '{}' -ErrorAction Stop",
        q(path)
    ))?;
    Ok(())
}

// ---------- Otros ----------

/// Crea un punto de restauracion. Devuelve "OK" o "NOCREADO" (Windows limita a uno cada 24 h).
pub fn restore_point(desc: &str) -> Result<String> {
    let out = ps(&format!(
        "Enable-ComputerRestore -Drive ($env:SystemDrive + '\\') -ErrorAction SilentlyContinue; \
         Checkpoint-Computer -Description '{}' -RestorePointType MODIFY_SETTINGS -ErrorAction Stop \
         -WarningAction SilentlyContinue -WarningVariable w; \
         if ($w) {{ 'NOCREADO' }} else {{ 'OK' }}",
        q(desc)
    ))?;
    Ok(out.trim().to_string())
}

/// TRIM en los volumenes fijos. Devuelve una linea por volumen.
pub fn trim_volumes() -> Result<String> {
    ps("Get-Volume | Where-Object { $_.DriveLetter -and $_.DriveType -eq 'Fixed' } | ForEach-Object { \
        try { Optimize-Volume -DriveLetter $_.DriveLetter -ReTrim -ErrorAction Stop; 'OK:' + $_.DriveLetter } \
        catch { 'OMITIDO:' + $_.DriveLetter + ':' + $_.Exception.Message } }")
}

/// Entrecomilla un argumento segun las reglas de Windows (CommandLineToArgvW).
pub fn quote_arg(a: &str) -> String {
    if !a.is_empty() && !a.contains([' ', '\t', '"']) {
        return a.to_string();
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in a.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(slashes * 2 + 1));
                out.push('"');
                slashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(slashes));
                out.push(c);
                slashes = 0;
            }
        }
    }
    out.push_str(&"\\".repeat(slashes * 2));
    out.push('"');
    out
}

/// Relanza este programa con permisos de administrador (aparece el aviso UAC).
pub fn relaunch_elevated(args: &[String]) -> Result<()> {
    let exe = std::env::current_exe()?;
    let exe = exe.to_string_lossy().to_string();
    let arglist = args
        .iter()
        .map(|a| quote_arg(a))
        .collect::<Vec<_>>()
        .join(" ");
    let script = if arglist.is_empty() {
        format!("Start-Process -FilePath '{}' -Verb RunAs", q(&exe))
    } else {
        format!(
            "Start-Process -FilePath '{}' -ArgumentList '{}' -Verb RunAs",
            q(&exe),
            q(&arglist)
        )
    };
    ps(&script)?;
    Ok(())
}

/// RAM total en GB (redondeada hacia abajo), para sugerir el limite de WSL.
pub fn total_ram_gb() -> u32 {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct MemStatus {
            length: u32,
            load: u32,
            total_phys: u64,
            avail_phys: u64,
            total_page: u64,
            avail_page: u64,
            total_virtual: u64,
            avail_virtual: u64,
            avail_ext: u64,
        }
        extern "system" {
            fn GlobalMemoryStatusEx(m: *mut MemStatus) -> i32;
        }
        let mut m = MemStatus {
            length: std::mem::size_of::<MemStatus>() as u32,
            load: 0,
            total_phys: 0,
            avail_phys: 0,
            total_page: 0,
            avail_page: 0,
            total_virtual: 0,
            avail_virtual: 0,
            avail_ext: 0,
        };
        // SAFETY: estructura valida con `length` inicializado, como exige la API.
        if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 {
            return ((m.total_phys + (1 << 29)) >> 30) as u32;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcard_matching() {
        assert!(wild_match("MSTeams", "msteams"));
        assert!(!wild_match("MSTeams", "MSTeams2"));
        assert!(wild_match(
            "MicrosoftWindows.NarratorExtension-*",
            "MicrosoftWindows.NarratorExtension-en-US"
        ));
        assert!(wild_match(
            "*Narrator*",
            "MicrosoftWindows.NarratorScript.x"
        ));
        assert!(wild_match("A*B*C", "aXXbYYc"));
        assert!(!wild_match("A*B*C", "aXXcYYb"));
        assert!(!wild_match("a*b", "a"));
    }

    #[test]
    fn quoting_follows_windows_rules() {
        assert_eq!(quote_arg("apply"), "apply");
        assert_eq!(quote_arg(r"D:\Unity"), r"D:\Unity");
        assert_eq!(quote_arg(r"D:\My Games\"), r#""D:\My Games\\""#);
        assert_eq!(quote_arg(r#"a"b"#), r#""a\"b""#);
        assert_eq!(quote_arg(""), r#""""#);
    }

    #[cfg(windows)]
    #[test]
    fn system_tools_resolve_and_run() {
        for t in ["powershell.exe", "sc.exe", "fltmc.exe", "dism.exe"] {
            assert!(system_tool(t).is_file(), "{t}");
        }
        assert_eq!(ps("'hola'").unwrap().trim(), "hola");
    }

    /// Solo lectura: las consultas reales que usan las fases.
    #[cfg(windows)]
    #[test]
    fn read_only_queries_work() {
        assert!(service_start("EventLog").is_some());
        assert!(service_start("winlite-no-existe").is_none());
        assert!(task_state(r"\winlite\", "no-existe").is_none());
        let all = appx_list(false).unwrap();
        assert!(appx_match(&all, &["winlite.no.existe".into()]).is_empty());
    }
}
