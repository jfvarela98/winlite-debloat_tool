//! Navegadores basados en Chromium: deteccion, directivas (registro) y flags (`Local State`).
//!
//! Directivas verificadas contra las plantillas de Chromium 159 y la documentacion de Edge.
//! Flags verificados contra `chrome/browser/about_flags.cc` de Chromium 159: solo se incluyen
//! los que aun existen y no vienen ya activados (o sirven para forzar la GPU en equipos vetados).
use crate::profile::{RegItem, RegValue};
use crate::sys;
use anyhow::{anyhow, Context, Result};
use serde_json::{Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

/// Fase interna de las directivas de navegador (no es una fase de la linea de comandos).
pub const PHASE: u8 = 8;

// ---------- Catalogo ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Memory,
    Ai,
    Telemetry,
    Extras,
}

impl Group {
    pub const ALL: [Group; 4] = [Group::Memory, Group::Ai, Group::Telemetry, Group::Extras];

    pub fn title(self) -> &'static str {
        match self {
            Group::Memory => "Memoria y rendimiento",
            Group::Ai => "Funciones de IA",
            Group::Telemetry => "Telemetría y privacidad",
            Group::Extras => "Promociones y extras",
        }
    }
}

#[derive(Debug)]
pub struct Tweak {
    pub name: &'static str,
    pub value: u32,
    pub desc: &'static str,
    pub group: Group,
    /// false = tiene una contrapartida: se muestra, pero empieza sin marcar.
    pub recommended: bool,
}

const fn t(name: &'static str, value: u32, group: Group, desc: &'static str) -> Tweak {
    Tweak {
        name,
        value,
        desc,
        group,
        recommended: true,
    }
}

/// Opcional: tiene una contrapartida y el usuario decide.
const fn opt(name: &'static str, value: u32, group: Group, desc: &'static str) -> Tweak {
    Tweak {
        name,
        value,
        desc,
        group,
        recommended: false,
    }
}

use Group::{Ai, Extras, Memory, Telemetry};

/// Directivas comunes a Chromium (Chrome, Brave, Vivaldi, Chromium).
const COMMON: &[Tweak] = &[
    t(
        "BackgroundModeEnabled",
        0,
        Memory,
        "No seguir en segundo plano al cerrar",
    ),
    t(
        "HighEfficiencyModeEnabled",
        1,
        Memory,
        "Ahorro de memoria: descargar pestañas inactivas",
    ),
    t(
        "BackgroundTabFreezingEnabled",
        1,
        Memory,
        "Congelar pestañas en segundo plano",
    ),
    opt(
        "MemorySaverModeSavings",
        2,
        Memory,
        "Ahorro de memoria al máximo (las pestañas se recargan antes)",
    ),
    opt(
        "NetworkPredictionOptions",
        2,
        Memory,
        "Sin precarga de páginas (ahorra RAM y datos, carga algo más lento)",
    ),
    t(
        "GenAILocalFoundationalModelSettings",
        1,
        Ai,
        "No descargar el modelo de IA local (varios GB)",
    ),
    t(
        "BuiltInAIAPIsEnabled",
        0,
        Ai,
        "Sin APIs de IA integradas para las webs",
    ),
    t(
        "DevToolsGenAiSettings",
        2,
        Ai,
        "Sin IA en las herramientas de desarrollo",
    ),
    t(
        "MetricsReportingEnabled",
        0,
        Telemetry,
        "No enviar estadísticas de uso ni fallos",
    ),
    t(
        "UrlKeyedAnonymizedDataCollectionEnabled",
        0,
        Telemetry,
        "No enviar las direcciones que visitas",
    ),
    t("FeedbackSurveysEnabled", 0, Telemetry, "Sin encuestas"),
    opt(
        "SpellCheckServiceEnabled",
        0,
        Telemetry,
        "Corrector solo local (sin el servicio en la nube)",
    ),
    opt(
        "SearchSuggestEnabled",
        0,
        Telemetry,
        "Sin sugerencias al escribir en la barra de direcciones",
    ),
    t(
        "DefaultBrowserSettingEnabled",
        0,
        Extras,
        "No preguntar por el navegador predeterminado",
    ),
    t("PromotionsEnabled", 0, Extras, "Sin promociones"),
    opt(
        "EnableMediaRouter",
        0,
        Extras,
        "Desactivar Google Cast (dejas de poder enviar a la TV)",
    ),
];

const CHROME_ONLY: &[Tweak] = &[
    t("GeminiSettings", 1, Ai, "Sin Gemini integrado"),
    t(
        "AIModeSettings",
        1,
        Ai,
        "Sin Modo IA en la barra de direcciones",
    ),
    t("HelpMeWriteSettings", 2, Ai, "Sin «Ayúdame a escribir»"),
    t("CreateThemesSettings", 2, Ai, "Sin temas generados con IA"),
    t(
        "SearchContentSharingSettings",
        1,
        Ai,
        "No compartir el contenido de la página con el Modo IA",
    ),
    t(
        "ShoppingListEnabled",
        0,
        Extras,
        "Sin seguimiento de precios",
    ),
    t(
        "NTPCardsVisible",
        0,
        Extras,
        "Sin tarjetas en la página de pestaña nueva",
    ),
    t(
        "PromotionalTabsEnabled",
        0,
        Extras,
        "Sin pestañas promocionales",
    ),
];

const EDGE: &[Tweak] = &[
    t(
        "StartupBoostEnabled",
        0,
        Memory,
        "No precargar Edge al iniciar Windows",
    ),
    t(
        "BackgroundModeEnabled",
        0,
        Memory,
        "No seguir en segundo plano al cerrar",
    ),
    t(
        "SleepingTabsEnabled",
        1,
        Memory,
        "Suspender pestañas inactivas",
    ),
    opt(
        "NetworkPredictionOptions",
        2,
        Memory,
        "Sin precarga de páginas (ahorra RAM y datos, carga algo más lento)",
    ),
    t(
        "GenAILocalFoundationalModelSettings",
        1,
        Ai,
        "No descargar el modelo de IA local (varios GB)",
    ),
    t(
        "BuiltInAIAPIsEnabled",
        0,
        Ai,
        "Sin APIs de IA integradas para las webs",
    ),
    t("HubsSidebarEnabled", 0, Ai, "Sin barra lateral ni Copilot"),
    t("CopilotPageContext", 0, Ai, "Copilot no lee la página"),
    t(
        "Microsoft365CopilotChatIconEnabled",
        0,
        Ai,
        "Sin icono de Copilot",
    ),
    t(
        "EdgeHistoryAISearchEnabled",
        0,
        Ai,
        "Sin búsqueda con IA en el historial",
    ),
    t(
        "DiagnosticData",
        0,
        Telemetry,
        "No enviar datos de diagnóstico",
    ),
    t(
        "PersonalizationReportingEnabled",
        0,
        Telemetry,
        "No usar tu historial para anuncios",
    ),
    t(
        "UserFeedbackAllowed",
        0,
        Telemetry,
        "Sin envío de comentarios ni encuestas",
    ),
    t(
        "EdgeShoppingAssistantEnabled",
        0,
        Extras,
        "Sin asistente de compras",
    ),
    t(
        "ShowRecommendationsEnabled",
        0,
        Extras,
        "Sin recomendaciones",
    ),
    t(
        "SpotlightExperiencesAndRecommendationsEnabled",
        0,
        Extras,
        "Sin sugerencias de Microsoft",
    ),
    t("ShowMicrosoftRewards", 0, Extras, "Sin Microsoft Rewards"),
    t(
        "NewTabPageContentEnabled",
        0,
        Extras,
        "Pestaña nueva sin noticias",
    ),
    t(
        "HideFirstRunExperience",
        1,
        Extras,
        "Sin asistente de bienvenida",
    ),
    t(
        "DefaultBrowserSettingEnabled",
        0,
        Extras,
        "No preguntar por el navegador predeterminado",
    ),
    t(
        "ShowAcrobatSubscriptionButton",
        0,
        Extras,
        "Sin botón de suscripción en los PDF",
    ),
];

const BRAVE_ONLY: &[Tweak] = &[
    t("BraveAIChatEnabled", 0, Ai, "Sin Leo (chat con IA)"),
    t("BraveP3AEnabled", 0, Telemetry, "Sin analítica P3A"),
    t(
        "BraveStatsPingEnabled",
        0,
        Telemetry,
        "Sin ping de estadísticas",
    ),
    t(
        "BraveWebDiscoveryEnabled",
        0,
        Telemetry,
        "Sin Web Discovery",
    ),
    t("BraveRewardsDisabled", 1, Extras, "Sin Brave Rewards"),
    t(
        "BraveWalletDisabled",
        1,
        Extras,
        "Sin cartera de criptomonedas",
    ),
    t("BraveVPNDisabled", 1, Extras, "Sin Brave VPN"),
    t("BraveNewsDisabled", 1, Extras, "Sin Brave News"),
    t("BraveTalkDisabled", 1, Extras, "Sin Brave Talk"),
];

#[derive(Debug, PartialEq, Eq)]
pub struct Flag {
    pub id: &'static str,
    /// Texto exacto que guarda el navegador en `enabled_labs_experiments`.
    pub entry: &'static str,
    pub desc: &'static str,
    pub recommended: bool,
}

pub const FLAGS: &[Flag] = &[
    Flag {
        id: "enable-parallel-downloading",
        entry: "enable-parallel-downloading@1",
        desc: "Descargas en paralelo (descargas grandes más rápidas)",
        recommended: true,
    },
    Flag {
        id: "enable-gpu-rasterization",
        entry: "enable-gpu-rasterization@1",
        desc: "Forzar rasterizado por GPU (ya viene activo en la mayoría de equipos)",
        recommended: false,
    },
    Flag {
        id: "enable-zero-copy",
        entry: "enable-zero-copy@1",
        desc: "Zero-copy (efecto pequeño; puede dar fallos gráficos con algunos drivers)",
        recommended: false,
    },
    Flag {
        id: "ignore-gpu-blocklist",
        entry: "ignore-gpu-blocklist",
        desc: "Usar la GPU aunque esté vetada (solo GPUs antiguas; puede ser inestable)",
        recommended: false,
    },
];

// ---------- Navegadores conocidos ----------

#[derive(Clone, Copy)]
enum Base {
    ProgramFiles,
    ProgramFilesX86,
    Local,
    Roaming,
}

pub struct Kind {
    pub id: &'static str,
    pub name: &'static str,
    /// Clave de directivas bajo HKLM; None = el navegador no las admite.
    pub policy_key: Option<&'static str>,
    tweaks: &'static [&'static [Tweak]],
    exes: &'static [(Base, &'static str)],
    data: (Base, &'static str),
    app_path: Option<&'static str>,
}

impl Kind {
    pub fn tweaks(&self) -> impl Iterator<Item = &'static Tweak> + '_ {
        self.tweaks.iter().flat_map(|t| t.iter())
    }
}

macro_rules! in_program_dirs {
    ($p:literal) => {
        &[
            (Base::ProgramFiles, $p),
            (Base::ProgramFilesX86, $p),
            (Base::Local, $p),
        ]
    };
}

pub const KINDS: &[Kind] = &[
    Kind {
        id: "chrome",
        name: "Google Chrome",
        policy_key: Some(r"SOFTWARE\Policies\Google\Chrome"),
        tweaks: &[COMMON, CHROME_ONLY],
        exes: in_program_dirs!(r"Google\Chrome\Application\chrome.exe"),
        data: (Base::Local, r"Google\Chrome\User Data"),
        app_path: Some("chrome.exe"),
    },
    Kind {
        id: "edge",
        name: "Microsoft Edge",
        policy_key: Some(r"SOFTWARE\Policies\Microsoft\Edge"),
        tweaks: &[EDGE],
        exes: in_program_dirs!(r"Microsoft\Edge\Application\msedge.exe"),
        data: (Base::Local, r"Microsoft\Edge\User Data"),
        app_path: Some("msedge.exe"),
    },
    Kind {
        id: "brave",
        name: "Brave",
        policy_key: Some(r"SOFTWARE\Policies\BraveSoftware\Brave"),
        tweaks: &[COMMON, BRAVE_ONLY],
        exes: in_program_dirs!(r"BraveSoftware\Brave-Browser\Application\brave.exe"),
        data: (Base::Local, r"BraveSoftware\Brave-Browser\User Data"),
        app_path: Some("brave.exe"),
    },
    Kind {
        id: "vivaldi",
        name: "Vivaldi",
        policy_key: Some(r"SOFTWARE\Policies\Vivaldi"),
        tweaks: &[COMMON],
        exes: in_program_dirs!(r"Vivaldi\Application\vivaldi.exe"),
        data: (Base::Local, r"Vivaldi\User Data"),
        app_path: Some("vivaldi.exe"),
    },
    Kind {
        id: "chromium",
        name: "Chromium",
        policy_key: Some(r"SOFTWARE\Policies\Chromium"),
        tweaks: &[COMMON],
        exes: in_program_dirs!(r"Chromium\Application\chrome.exe"),
        data: (Base::Local, r"Chromium\User Data"),
        app_path: None,
    },
    Kind {
        id: "opera",
        name: "Opera",
        policy_key: None,
        tweaks: &[],
        exes: &[
            (Base::Local, r"Programs\Opera\opera.exe"),
            (Base::ProgramFiles, r"Opera\opera.exe"),
        ],
        data: (Base::Roaming, r"Opera Software\Opera Stable"),
        app_path: None,
    },
    Kind {
        id: "operagx",
        name: "Opera GX",
        policy_key: None,
        tweaks: &[],
        exes: &[
            (Base::Local, r"Programs\Opera GX\opera.exe"),
            (Base::ProgramFiles, r"Opera GX\opera.exe"),
        ],
        data: (Base::Roaming, r"Opera Software\Opera GX Stable"),
        app_path: None,
    },
];

pub fn kind(id: &str) -> Option<&'static Kind> {
    KINDS.iter().find(|k| k.id == id)
}

/// Carpetas base donde buscar (separadas para poder probar la deteccion).
#[derive(Default)]
pub struct Roots {
    pub program_files: Option<PathBuf>,
    pub program_files_x86: Option<PathBuf>,
    pub local: Option<PathBuf>,
    pub roaming: Option<PathBuf>,
}

impl Roots {
    pub fn from_env() -> Roots {
        let var = |n: &str| std::env::var_os(n).map(PathBuf::from);
        Roots {
            program_files: var("ProgramW6432").or_else(|| var("ProgramFiles")),
            program_files_x86: var("ProgramFiles(x86)"),
            local: var("LOCALAPPDATA"),
            roaming: var("APPDATA"),
        }
    }

    fn join(&self, base: Base, rel: &str) -> Option<PathBuf> {
        let root = match base {
            Base::ProgramFiles => &self.program_files,
            Base::ProgramFilesX86 => &self.program_files_x86,
            Base::Local => &self.local,
            Base::Roaming => &self.roaming,
        };
        // Las rutas del catalogo usan `\`; asi las pruebas tambien pasan fuera de Windows.
        root.as_ref()
            .map(|r| rel.split('\\').fold(r.clone(), |p, part| p.join(part)))
    }
}

#[derive(Clone)]
pub struct Installed {
    pub id: &'static str,
    pub name: &'static str,
    pub exe: PathBuf,
    pub user_data: PathBuf,
    pub version: Option<String>,
}

impl Installed {
    pub fn local_state(&self) -> PathBuf {
        self.user_data.join("Local State")
    }
}

/// La carpeta con nombre de version que acompaña al ejecutable (p. ej. `159.0.8154.113`).
fn version_of(exe: &Path) -> Option<String> {
    let parse = |s: &str| -> Option<Vec<u32>> {
        let v: Vec<u32> = s
            .split('.')
            .map(|p| p.parse().ok())
            .collect::<Option<_>>()?;
        (v.len() >= 3).then_some(v)
    };
    fs::read_dir(exe.parent()?)
        .ok()?
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| parse(&n).map(|v| (v, n)))
        .max()
        .map(|(_, n)| n)
}

pub fn detect_in(roots: &Roots, app_path: impl Fn(&str) -> Option<PathBuf>) -> Vec<Installed> {
    KINDS
        .iter()
        .filter_map(|k| {
            let exe = k
                .exes
                .iter()
                .filter_map(|(b, rel)| roots.join(*b, rel))
                .find(|p| p.is_file())
                .or_else(|| k.app_path.and_then(&app_path).filter(|p| p.is_file()))?;
            let user_data = roots.join(k.data.0, k.data.1)?;
            Some(Installed {
                id: k.id,
                name: k.name,
                version: version_of(&exe),
                exe,
                user_data,
            })
        })
        .collect()
}

/// Navegadores instalados en este equipo.
pub fn detect() -> Vec<Installed> {
    detect_in(&Roots::from_env(), |exe| {
        let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe}");
        ["HKLM", "HKCU"]
            .iter()
            .find_map(|h| match sys::reg_get(h, &key, "") {
                Some(RegValue::Str(s)) => Some(PathBuf::from(s.trim_matches('"'))),
                _ => None,
            })
    })
}

/// Directiva del catalogo como entrada de registro.
pub fn reg_item(k: &Kind, t: &Tweak) -> Option<RegItem> {
    Some(RegItem {
        phase: PHASE,
        desc: format!("{}: {}", k.name, t.desc),
        hive: "HKLM".into(),
        path: k.policy_key?.into(),
        name: t.name.into(),
        value: RegValue::Dword(t.value),
    })
}

// ---------- Estado de ejecucion ----------

/// El navegador mantiene `lockfile` abierto en exclusiva mientras funciona.
pub fn is_running(user_data: &Path) -> bool {
    let lock = user_data.join("lockfile");
    if !lock.exists() {
        return false;
    }
    // Chrome permite leerlo, pero no escribirlo: hay que pedir acceso de escritura
    // (sin crear ni truncar, asi que un lockfile huerfano queda intacto).
    match fs::OpenOptions::new().write(true).open(&lock) {
        Ok(_) => false,
        // 32 = ERROR_SHARING_VIOLATION, 5 = acceso denegado.
        Err(e) => matches!(e.raw_os_error(), Some(32) | Some(5)),
    }
}

/// Cierra el navegador pidiendo cerrar sus ventanas (como pulsar la X). Solo se fuerzan los
/// procesos sin ventana (segundo plano). Si una pagina pide confirmacion, no se fuerza.
pub fn close(b: &Installed) -> Result<()> {
    let name = b
        .exe
        .file_stem()
        .ok_or_else(|| anyhow!("ruta sin nombre"))?
        .to_string_lossy()
        .replace('\'', "''");
    let exe = b.exe.to_string_lossy().replace('\'', "''");
    let report = sys::ps(&format!(
        "function p {{ @(Get-Process -Name '{name}' -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -eq '{exe}' }}) }}; \
         for ($i = 0; $i -lt 20; $i++) {{ $w = @(p | Where-Object {{ $_.MainWindowHandle -ne 0 }}); if (-not $w) {{ break }}; \
         $w | ForEach-Object {{ [void]$_.CloseMainWindow() }}; Start-Sleep -Milliseconds 500 }}; \
         Start-Sleep -Milliseconds 1500; \
         if (-not @(p | Where-Object {{ $_.MainWindowHandle -ne 0 }})) {{ p | Stop-Process -Force -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 800 }}; \
         p | ForEach-Object {{ '' + $_.Id + ' ventana=' + $_.MainWindowHandle + ' [' + $_.MainWindowTitle + ']' }}"
    ))?;
    // Windows tarda un instante en soltar el `lockfile` despues de salir el proceso.
    for _ in 0..20 {
        if !is_running(&b.user_data) {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let left: Vec<&str> = report
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    Err(anyhow!(
        "{} sigue abierto; ciérralo a mano y vuelve a aplicar (procesos restantes: {})",
        b.name,
        if left.is_empty() {
            "ninguno visible".to_string()
        } else {
            left.join("; ")
        }
    ))
}
// ---------- Flags en `Local State` ----------

const LABS: &str = "enabled_labs_experiments";

fn flag_name(entry: &str) -> &str {
    entry.split('@').next().unwrap_or(entry)
}

fn parse_state(text: &str) -> Result<Value> {
    let v: Value = serde_json::from_str(text).context("Local State no es un JSON válido")?;
    if !v.is_object() {
        return Err(anyhow!("Local State no tiene el formato esperado"));
    }
    Ok(v)
}

/// Entradas de flags guardadas en el contenido de un `Local State`.
pub fn flag_entries(text: &str) -> Result<Vec<String>> {
    Ok(parse_state(text)?["browser"][LABS]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| e.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default())
}

/// Quita las entradas de los flags `names` y añade `add`. Devuelve el texto nuevo y las
/// entradas que habia antes de esos flags (lo que hace falta para revertir).
pub fn edit_flags(text: &str, names: &[&str], add: &[String]) -> Result<(String, Vec<String>)> {
    let mut root = parse_state(text)?;
    let obj = root.as_object_mut().expect("comprobado en parse_state");
    let browser = obj
        .entry("browser")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| anyhow!("Local State: `browser` no es un objeto"))?;
    let labs = browser
        .entry(LABS)
        .or_insert_with(|| Value::Array(vec![]))
        .as_array_mut()
        .ok_or_else(|| anyhow!("Local State: la lista de flags no es un array"))?;
    let ours = |v: &Value| v.as_str().is_some_and(|s| names.contains(&flag_name(s)));
    let previous = labs
        .iter()
        .filter(|v| ours(v))
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    labs.retain(|v| !ours(v));
    labs.extend(add.iter().cloned().map(Value::String));
    Ok((serde_json::to_string(&root)?, previous))
}

/// Cambia los flags en disco, con el navegador cerrado. Escribe a un temporal y renombra
/// para no dejar el archivo a medias.
pub fn write_flags(local_state: &Path, names: &[&str], add: &[String]) -> Result<Vec<String>> {
    let user_data = local_state
        .parent()
        .ok_or_else(|| anyhow!("ruta inválida"))?;
    if is_running(user_data) {
        return Err(anyhow!("el navegador está abierto: ciérralo primero"));
    }
    let text = fs::read_to_string(local_state).with_context(|| {
        format!(
            "no se pudo leer {} (abre el navegador una vez)",
            local_state.display()
        )
    })?;
    let (new, previous) = edit_flags(&text, names, add)?;
    let tmp = local_state.with_extension("winlite.tmp");
    fs::write(&tmp, new).context("no se pudo escribir Local State")?;
    fs::rename(&tmp, local_state).context("no se pudo reemplazar Local State")?;
    Ok(previous)
}

/// Flags del catalogo ya activos en ese navegador.
pub fn active_flags(b: &Installed) -> Vec<bool> {
    let entries = fs::read_to_string(b.local_state())
        .ok()
        .and_then(|t| flag_entries(&t).ok())
        .unwrap_or_default();
    FLAGS
        .iter()
        .map(|f| entries.iter().any(|e| e == f.entry))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("winlite-br-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn catalog_has_no_duplicates_and_uses_known_keys() {
        for k in KINDS {
            let mut names: Vec<&str> = k.tweaks().map(|t| t.name).collect();
            let n = names.len();
            names.sort_unstable();
            names.dedup();
            assert_eq!(n, names.len(), "{} repite directivas", k.id);
            assert_eq!(k.policy_key.is_some(), n > 0, "{}", k.id);
        }
        // StartupBoostEnabled es de Edge; Chrome no la tiene.
        assert!(!kind("chrome")
            .unwrap()
            .tweaks()
            .any(|t| t.name == "StartupBoostEnabled"));
        assert!(kind("edge")
            .unwrap()
            .tweaks()
            .any(|t| t.name == "StartupBoostEnabled"));
        for f in FLAGS {
            assert_eq!(flag_name(f.entry), f.id);
        }
    }

    #[test]
    fn detects_only_installed_browsers_with_their_version() {
        let root = scratch("detect");
        let app = root.join("pf/Google/Chrome/Application");
        fs::create_dir_all(app.join("99.0.1.2")).unwrap();
        fs::create_dir_all(app.join("159.0.8154.113")).unwrap();
        fs::write(app.join("chrome.exe"), "x").unwrap();
        let custom = root.join("otro/brave.exe");
        fs::create_dir_all(custom.parent().unwrap()).unwrap();
        fs::write(&custom, "x").unwrap();
        let roots = Roots {
            program_files: Some(root.join("pf")),
            local: Some(root.join("local")),
            ..Roots::default()
        };
        let found = detect_in(&roots, |exe| (exe == "brave.exe").then(|| custom.clone()));
        let ids: Vec<&str> = found.iter().map(|b| b.id).collect();
        assert_eq!(ids, ["chrome", "brave"]);
        assert_eq!(found[0].version.as_deref(), Some("159.0.8154.113"));
        assert!(found[0].user_data.ends_with("User Data"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn editing_flags_keeps_everything_else_and_can_be_undone() {
        let src = r#"{"browser":{"enabled_labs_experiments":["otro-flag@2","enable-zero-copy@2"],"x":1},"n":13345678901234567,"f":0.1}"#;
        let names = ["enable-zero-copy", "enable-parallel-downloading"];
        let add = vec![
            "enable-zero-copy@1".to_string(),
            "enable-parallel-downloading@1".to_string(),
        ];
        let (new, previous) = edit_flags(src, &names, &add).unwrap();
        assert_eq!(previous, ["enable-zero-copy@2"]);
        assert_eq!(
            flag_entries(&new).unwrap(),
            [
                "otro-flag@2",
                "enable-zero-copy@1",
                "enable-parallel-downloading@1"
            ]
        );
        assert!(new.contains("13345678901234567") && new.contains("\"x\":1"));
        let (back, _) = edit_flags(&new, &names, &previous).unwrap();
        assert_eq!(
            flag_entries(&back).unwrap(),
            ["otro-flag@2", "enable-zero-copy@2"]
        );
    }

    #[test]
    fn flags_are_created_when_missing_and_bad_files_are_rejected() {
        let (new, previous) = edit_flags("{}", &["a"], &["a@1".into()]).unwrap();
        assert!(previous.is_empty());
        assert_eq!(flag_entries(&new).unwrap(), ["a@1"]);
        assert!(edit_flags("[]", &["a"], &[]).is_err());
        assert!(edit_flags("no es json", &["a"], &[]).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn open_lockfile_means_running_and_blocks_writing() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = scratch("lock");
        let state = d.join("Local State");
        fs::write(&state, "{}").unwrap();
        assert!(!is_running(&d));
        let held = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(1) // como Chrome: los demas solo pueden leer
            .open(d.join("lockfile"))
            .unwrap();
        assert!(is_running(&d));
        assert!(write_flags(&state, &["a"], &["a@1".into()]).is_err());
        assert_eq!(fs::read_to_string(&state).unwrap(), "{}");
        drop(held);
        write_flags(&state, &["a"], &["a@1".into()]).unwrap();
        assert!(fs::read_to_string(&state).unwrap().contains("a@1"));
        fs::remove_dir_all(&d).unwrap();
    }

    /// Abre un Chrome con perfil desechable, lo cierra y escribe un flag.
    /// Solo en CI: `close` cerraria tambien las ventanas del usuario.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn closes_a_real_chrome_before_writing_flags() {
        assert_eq!(std::env::var("CI").as_deref(), Ok("true"), "solo en CI");
        let mut b = detect().into_iter().find(|b| b.id == "chrome").unwrap();
        b.user_data = scratch("close");
        let mut child = std::process::Command::new(&b.exe)
            .arg(format!("--user-data-dir={}", b.user_data.display()))
            .args([
                "--no-first-run",
                "--no-default-browser-check",
                "about:blank",
            ])
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_secs(10));
        assert!(is_running(&b.user_data), "Chrome no arranco");
        if let Err(e) = close(&b) {
            let all = sys::ps("Get-CimInstance Win32_Process -Filter \"Name='chrome.exe'\" | ForEach-Object { '' + $_.ProcessId + ' padre=' + $_.ParentProcessId + ' ' + $_.CommandLine }");
            panic!("{e}\n{all:?}");
        }
        assert!(!is_running(&b.user_data));
        let _ = child.wait();
        write_flags(
            &b.local_state(),
            &["enable-parallel-downloading"],
            &["enable-parallel-downloading@1".into()],
        )
        .unwrap();
        assert!(active_flags(&b)[0]);
    }
}
