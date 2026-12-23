//! Esquema de los perfiles TOML y carga de perfiles.
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};

/// Fases disponibles: (numero, nombre).
pub const PHASES: &[(u8, &str)] = &[
    (1, "Punto de restauracion"),
    (2, "Telemetria, privacidad, servicios y tareas"),
    (3, "Programas de inicio y apps de Microsoft"),
    (4, "Interfaz y rendimiento visual"),
    (5, "Limpieza de disco (temporales, componentes, TRIM)"),
    (6, "Exclusiones de Defender"),
    (7, "Limite de RAM para WSL2/Docker"),
];

/// Valor de registro: numero (DWORD) o texto (REG_SZ).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RegValue {
    Dword(u32),
    Str(String),
}

#[derive(Debug, Clone, Deserialize)]
pub struct RegItem {
    pub phase: u8,
    pub desc: String,
    /// "HKLM" o "HKCU"
    pub hive: String,
    pub path: String,
    pub name: String,
    pub value: RegValue,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ServiceItem {
    pub phase: u8,
    pub desc: String,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TaskItem {
    pub phase: u8,
    pub desc: String,
    pub path: String,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct StartupCfg {
    /// Programas de inicio que NO se desactivan (coincidencia parcial, sin mayusculas).
    #[serde(default)]
    pub keep: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct AppxCfg {
    /// Nombres de paquetes Appx a quitar (admite comodines de PowerShell: *).
    #[serde(default)]
    pub remove: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct DefenderCfg {
    /// Carpetas a excluir del escaneo de Defender.
    #[serde(default)]
    pub exclusions: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct WslCfg {
    /// Limite de RAM para WSL2 en GB (0 = no tocar).
    #[serde(default)]
    pub memory_gb: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub startup: StartupCfg,
    #[serde(default)]
    pub appx: AppxCfg,
    #[serde(default)]
    pub defender: DefenderCfg,
    #[serde(default)]
    pub wsl: WslCfg,
    #[serde(default)]
    pub reg: Vec<RegItem>,
    #[serde(default)]
    pub service: Vec<ServiceItem>,
    #[serde(default)]
    pub task: Vec<TaskItem>,
}

const DEFAULT_TOML: &str = include_str!("../profiles/default.toml");
const NITRO5_TOML: &str = include_str!("../profiles/nitro5.toml");

pub fn parse(text: &str) -> Result<Profile> {
    let p: Profile = toml::from_str(text).context("perfil TOML invalido")?;
    validate(&p)?;
    Ok(p)
}

fn validate(p: &Profile) -> Result<()> {
    for r in &p.reg {
        let h = r.hive.to_ascii_uppercase();
        if h != "HKLM" && h != "HKCU" {
            return Err(anyhow!("hive no soportado '{}' en '{}'", r.hive, r.desc));
        }
        if r.phase != 2 && r.phase != 4 {
            return Err(anyhow!(
                "la fase {} no admite entradas reg ('{}')",
                r.phase,
                r.desc
            ));
        }
    }
    for s in &p.service {
        if s.phase != 2 && s.phase != 4 {
            return Err(anyhow!(
                "la fase {} no admite servicios ('{}')",
                s.phase,
                s.desc
            ));
        }
    }
    for t in &p.task {
        if t.phase != 2 && t.phase != 4 {
            return Err(anyhow!(
                "la fase {} no admite tareas ('{}')",
                t.phase,
                t.desc
            ));
        }
        if !t.path.starts_with('\\') || !t.path.ends_with('\\') {
            return Err(anyhow!(
                "la ruta de tarea debe empezar y terminar con \\: '{}'",
                t.path
            ));
        }
    }
    Ok(())
}

/// Carga un perfil: sin argumento = "default"; "default"/"nitro5" = incluidos; otro valor = ruta a un .toml.
pub fn load(arg: Option<&str>) -> Result<Profile> {
    match arg {
        None | Some("default") => parse(DEFAULT_TOML),
        Some("nitro5") => parse(NITRO5_TOML),
        Some(path) => {
            let text = std::fs::read_to_string(path)
                .with_context(|| format!("no se pudo leer el perfil '{}'", path))?;
            parse(&text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_profile_parses() {
        let p = load(None).unwrap();
        assert_eq!(p.name, "default");
        assert!(p.reg.len() > 10);
        assert!(p.service.iter().any(|s| s.name == "DiagTrack"));
    }

    #[test]
    fn nitro5_profile_parses_and_keeps_startup() {
        let p = load(Some("nitro5")).unwrap();
        assert_eq!(p.name, "nitro5");
        assert!(p.startup.keep.iter().any(|k| k == "Twinkle Tray"));
    }

    #[test]
    fn profiles_include_chrome_policies() {
        for arg in [None, Some("nitro5")] {
            let p = load(arg).unwrap();
            for name in ["BackgroundModeEnabled", "StartupBoostEnabled", "MetricsReportingEnabled"] {
                assert!(
                    p.reg.iter().any(|r| r.hive == "HKLM"
                        && r.path == r"SOFTWARE\Policies\Google\Chrome"
                        && r.name == name),
                    "falta {}",
                    name
                );
            }
        }
    }

    #[test]
    fn reg_values_parse_both_kinds() {
        let p = parse(
            r#"
name = "t"
[[reg]]
phase = 4
desc = "a"
hive = "HKCU"
path = 'Software\X'
name = "A"
value = 1
[[reg]]
phase = 4
desc = "b"
hive = "HKCU"
path = 'Software\X'
name = "B"
value = "0"
"#,
        )
        .unwrap();
        assert_eq!(p.reg[0].value, RegValue::Dword(1));
        assert_eq!(p.reg[1].value, RegValue::Str("0".into()));
    }

    #[test]
    fn invalid_phase_is_rejected() {
        let r = parse(
            r#"
name = "t"
[[service]]
phase = 9
desc = "x"
name = "X"
"#,
        );
        assert!(r.is_err());
    }
}
