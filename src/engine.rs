//! Logica de auditoria, aplicacion y reversion por fases.
use crate::profile::{Profile, RegItem, RegValue, ServiceItem, TaskItem, PHASES};
use crate::{browser, out, power, say, sys};
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Valor de StartupApproved que equivale a "desactivado" en el Administrador de tareas.
pub const STARTUP_DISABLED: [u8; 12] = [3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// (hive, clave Run, clave StartupApproved)
const RUN_SOURCES: &[(&str, &str, &str)] = &[
    (
        "HKCU",
        r"Software\Microsoft\Windows\CurrentVersion\Run",
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
    ),
    (
        "HKLM",
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run",
    ),
    (
        "HKLM",
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run32",
    ),
];

// ---------- Respaldo ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Backup {
    Reg {
        hive: String,
        path: String,
        name: String,
        existed: bool,
        old: Option<RegValue>,
        label: String,
    },
    Service {
        name: String,
        old_start: u32,
        #[serde(default)]
        delayed: bool,
        label: String,
    },
    Task {
        path: String,
        name: String,
        label: String,
    },
    Startup {
        hive: String,
        path: String,
        name: String,
        existed: bool,
        old: Option<Vec<u8>>,
        label: String,
    },
    Defender {
        path: String,
        label: String,
    },
    File {
        path: String,
        existed: bool,
        bak_path: Option<String>,
        label: String,
    },
    /// Flags de un navegador en su `Local State`.
    Flags {
        path: String,
        names: Vec<String>,
        previous: Vec<String>,
        label: String,
    },
    /// Plan de energia que estaba activo.
    Power {
        previous: String,
        created: bool,
        label: String,
    },
}

impl Backup {
    pub fn label(&self) -> &str {
        match self {
            Backup::Reg { label, .. }
            | Backup::Service { label, .. }
            | Backup::Task { label, .. }
            | Backup::Startup { label, .. }
            | Backup::Defender { label, .. }
            | Backup::File { label, .. }
            | Backup::Flags { label, .. }
            | Backup::Power { label, .. } => label,
        }
    }
}

pub fn backup_dir() -> PathBuf {
    let base = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("backups")
}

/// Carpeta alternativa si no se puede escribir junto al .exe (USB protegido, Archivos de programa...).
pub fn fallback_backup_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("winlite")
        .join("backups")
}

fn write_backup(dir: &Path, tag: &str, json: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let stamp = now_secs();
    let mut n = 0;
    loop {
        let suffix = if n == 0 {
            String::new()
        } else {
            format!("_{n}")
        };
        let file = dir.join(format!("backup_{tag}_{stamp}{suffix}.json"));
        // create_new: nunca se pisa un respaldo anterior.
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file)
        {
            Ok(mut f) => {
                f.write_all(json.as_bytes())?;
                return Ok(file);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ---------- Contexto ----------

pub struct Ctx {
    pub audit: bool,
    pub yes: bool,
    pub profile: Profile,
    /// Cambios que fallaron al aplicar.
    pub failures: usize,
    /// Ultimo archivo de respaldo escrito.
    pub last_backup: Option<PathBuf>,
    backups: Vec<Backup>,
}

impl Ctx {
    pub fn new(profile: Profile, audit: bool, yes: bool) -> Self {
        Ctx {
            audit,
            yes,
            profile,
            failures: 0,
            last_backup: None,
            backups: vec![],
        }
    }

    pub fn fail(&mut self, what: &str, e: impl std::fmt::Display) {
        self.failures += 1;
        say!("FALLO: {} -> {}", what, e);
    }

    pub fn confirm(&self, msg: &str) -> bool {
        if self.yes {
            return true;
        }
        print!("{} [s/N]: ", msg);
        let _ = io::stdout().flush();
        let mut line = String::new();
        if io::stdin().read_line(&mut line).is_err() {
            return false;
        }
        is_yes(&line)
    }

    pub fn save_backup(&mut self, tag: &str) {
        if self.backups.is_empty() {
            return;
        }
        let res = serde_json::to_string_pretty(&self.backups)
            .map_err(io::Error::from)
            .and_then(|json| {
                write_backup(&backup_dir(), tag, &json)
                    .or_else(|_| write_backup(&fallback_backup_dir(), tag, &json))
            });
        match res {
            Ok(file) => {
                say!("Respaldo guardado: {}", file.display());
                say!("Para revertir: winlite-cli revert \"{}\"", file.display());
                self.last_backup = Some(file);
            }
            Err(e) => self.fail("guardar el respaldo (los cambios NO se podran revertir)", e),
        }
        self.backups.clear();
    }
}

pub fn is_yes(s: &str) -> bool {
    matches!(
        s.trim().to_ascii_lowercase().as_str(),
        "s" | "si" | "y" | "yes"
    )
}

// ---------- Filas de estado (fases 2 y 4) ----------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum St {
    Applied,
    Pending,
    Missing,
}

#[derive(Clone)]
pub enum Item {
    Reg(RegItem, Option<RegValue>),
    Svc(ServiceItem, u32),
    Task(TaskItem),
}

#[derive(Clone)]
pub struct Row {
    pub st: St,
    pub cur: String,
    pub desc: String,
    pub item: Item,
}

impl Row {
    /// Valor que dejara el cambio.
    pub fn target(&self) -> String {
        match &self.item {
            Item::Reg(i, _) => fmt_val(&i.value),
            Item::Svc(..) | Item::Task(_) => "Disabled".to_string(),
        }
    }

    /// Ubicacion tecnica del cambio.
    pub fn detail(&self) -> String {
        match &self.item {
            Item::Reg(i, _) => format!("{}\\{} : {}", i.hive, i.path, i.name),
            Item::Svc(i, _) => format!("Servicio {}", i.name),
            Item::Task(i) => format!("Tarea {}{}", i.path, i.name),
        }
    }
}

fn fmt_val(v: &RegValue) -> String {
    match v {
        RegValue::Dword(n) => n.to_string(),
        RegValue::Str(s) => s.clone(),
    }
}

fn start_name(n: u32) -> &'static str {
    match n {
        0 => "Boot",
        1 => "System",
        2 => "Automatic",
        3 => "Manual",
        4 => "Disabled",
        _ => "?",
    }
}

fn print_row(st: St, desc: &str, cur: &str) {
    let tag = match st {
        St::Applied => "[ OK ]",
        St::Pending => "[PEND]",
        St::Missing => "[ -- ]",
    };
    say!("  {} {}  ({})", tag, desc, cur);
}

fn reg_row(i: RegItem) -> Row {
    let cur = sys::reg_get(&i.hive, &i.path, &i.name);
    let (st, txt) = match &cur {
        None => (St::Pending, "sin definir".to_string()),
        Some(v) if *v == i.value => (St::Applied, fmt_val(v)),
        Some(v) => (St::Pending, fmt_val(v)),
    };
    Row {
        st,
        cur: txt,
        desc: i.desc.clone(),
        item: Item::Reg(i, cur),
    }
}

pub fn collect_rows(p: &Profile, phase: u8) -> Vec<Row> {
    let mut rows = vec![];
    for i in p.reg.iter().filter(|i| i.phase == phase) {
        rows.push(reg_row(i.clone()));
    }
    for i in p.service.iter().filter(|i| i.phase == phase) {
        let (st, txt, old) = match sys::service_start(&i.name) {
            None => (St::Missing, "no existe".to_string(), 0),
            Some(4) => (St::Applied, "Disabled".to_string(), 4),
            Some(n) => (St::Pending, start_name(n).to_string(), n),
        };
        rows.push(Row {
            st,
            cur: txt,
            desc: format!("Servicio {}: {}", i.name, i.desc),
            item: Item::Svc(i.clone(), old),
        });
    }
    let wanted: Vec<(String, String)> = p
        .task
        .iter()
        .filter(|i| i.phase == phase)
        .map(|i| (i.path.clone(), i.name.clone()))
        .collect();
    let states = sys::task_states(&wanted);
    for i in p.task.iter().filter(|i| i.phase == phase) {
        let (st, txt) = match states.get(&(i.path.clone(), i.name.clone())) {
            None => (St::Missing, "no existe".to_string()),
            Some(s) if s == "Disabled" => (St::Applied, s.clone()),
            Some(s) => (St::Pending, s.clone()),
        };
        rows.push(Row {
            st,
            cur: txt,
            desc: format!("Tarea: {}", i.desc),
            item: Item::Task(i.clone()),
        });
    }
    rows
}

fn apply_row(ctx: &mut Ctx, r: &Row) -> Result<()> {
    match &r.item {
        Item::Reg(i, old) => {
            sys::reg_set(&i.hive, &i.path, &i.name, &i.value)?;
            ctx.backups.push(Backup::Reg {
                hive: i.hive.clone(),
                path: i.path.clone(),
                name: i.name.clone(),
                existed: old.is_some(),
                old: old.clone(),
                label: format!("{}\\{} : {}", i.hive, i.path, i.name),
            });
        }
        Item::Svc(i, old_start) => {
            let delayed = sys::service_delayed(&i.name);
            sys::service_disable(&i.name)?;
            ctx.backups.push(Backup::Service {
                name: i.name.clone(),
                old_start: *old_start,
                delayed,
                label: format!("Servicio {}", i.name),
            });
        }
        Item::Task(i) => {
            sys::task_set(&i.path, &i.name, false)?;
            ctx.backups.push(Backup::Task {
                path: i.path.clone(),
                name: i.name.clone(),
                label: format!("Tarea {}{}", i.path, i.name),
            });
        }
    }
    Ok(())
}

/// Algunas claves de directivas de HKLM las protege Windows y rechazan la escritura
/// incluso a un administrador (p. ej. Widgets en Windows 11 LTSC). No es un fallo de
/// winlite ni algo que el usuario pueda arreglar: se avisa y se sigue.
fn protected_by_windows(r: &Row, err: &str) -> bool {
    match &r.item {
        Item::Reg(i, _) => {
            i.hive.eq_ignore_ascii_case("HKLM")
                && i.path.to_ascii_lowercase().contains("\\policies\\")
                && err.contains("os error 5")
        }
        _ => false,
    }
}

/// Aplica las filas indicadas, una a una, registrando exito o fallo de cada una.
pub fn apply_rows(ctx: &mut Ctx, rows: &[Row]) {
    for r in rows {
        match apply_row(ctx, r) {
            Ok(_) => say!("OK: {}", r.desc),
            Err(e) if protected_by_windows(r, &e.to_string()) => {
                say!("AVISO: {} -> protegido por Windows, se omite", r.desc)
            }
            Err(e) => ctx.fail(&r.desc, e),
        }
        out::step();
    }
}

fn items_phase(ctx: &mut Ctx, n: u8) -> Result<()> {
    let rows = collect_rows(&ctx.profile, n);
    if rows.is_empty() {
        say!("  (sin entradas en este perfil)");
        return Ok(());
    }
    for r in &rows {
        print_row(r.st, &r.desc, &r.cur);
    }
    let pend: Vec<Row> = rows
        .iter()
        .filter(|r| r.st == St::Pending)
        .cloned()
        .collect();
    say!("Pendientes: {} de {}", pend.len(), rows.len());
    if ctx.audit || pend.is_empty() {
        return Ok(());
    }
    if !ctx.confirm(&format!("Aplicar {} cambios de esta fase?", pend.len())) {
        say!("Fase omitida.");
        return Ok(());
    }
    apply_rows(ctx, &pend);
    Ok(())
}

// ---------- Fase 1: punto de restauracion ----------

pub fn create_restore_point(ctx: &mut Ctx) {
    match sys::restore_point("winlite") {
        Ok(s) if s.contains("OK") => say!("Punto de restauracion creado."),
        Ok(_) => say!(
            "No se creo uno nuevo: ya existe uno de las ultimas 24 h (sirve igual como respaldo)."
        ),
        Err(e) => ctx.fail("crear el punto de restauracion", e),
    }
    out::step();
}

fn phase1(ctx: &mut Ctx) -> Result<()> {
    say!("Crea un punto de restauracion del sistema.");
    if !ctx.audit {
        create_restore_point(ctx);
    }
    Ok(())
}

// ---------- Fase 3: inicio y apps ----------

#[derive(Clone)]
pub struct StartupEntry {
    pub hive: &'static str,
    pub approved: &'static str,
    pub name: String,
    pub old: Option<Vec<u8>>,
    pub off: bool,
}

pub fn is_startup_off(bytes: &Option<Vec<u8>>) -> bool {
    match bytes {
        Some(b) => b.first().map(|x| x % 2 == 1).unwrap_or(false),
        None => false,
    }
}

/// Programas de las claves Run. Los de `keep` (coincidencia parcial) se omiten.
pub fn startup_plan(keep: &[String]) -> Vec<StartupEntry> {
    let mut plan = vec![];
    for (hive, run, approved) in RUN_SOURCES {
        for name in sys::reg_names(hive, run) {
            if name.is_empty() {
                continue;
            }
            let lname = name.to_ascii_lowercase();
            if keep
                .iter()
                .any(|k| !k.is_empty() && lname.contains(&k.to_ascii_lowercase()))
            {
                continue;
            }
            let old = sys::reg_get_bin(hive, approved, &name);
            let off = is_startup_off(&old);
            plan.push(StartupEntry {
                hive,
                approved,
                name,
                old,
                off,
            });
        }
    }
    plan
}

/// Paquetes Appx instalados que coinciden con los patrones del perfil.
pub fn find_appx(patterns: &[String]) -> Result<Vec<(String, String)>> {
    if patterns.is_empty() {
        return Ok(vec![]);
    }
    Ok(sys::appx_match(&sys::appx_list(sys::is_admin())?, patterns))
}

pub fn disable_startup(ctx: &mut Ctx, entries: &[StartupEntry]) {
    for e in entries {
        match sys::reg_set_bin(e.hive, e.approved, &e.name, &STARTUP_DISABLED) {
            Ok(_) => {
                ctx.backups.push(Backup::Startup {
                    hive: e.hive.to_string(),
                    path: e.approved.to_string(),
                    name: e.name.clone(),
                    existed: e.old.is_some(),
                    old: e.old.clone(),
                    label: format!("Inicio: {}", e.name),
                });
                say!("OK: {}", e.name);
            }
            Err(err) => ctx.fail(&e.name, err),
        }
        out::step();
    }
}

pub fn remove_appx(ctx: &mut Ctx, found: &[(String, String)]) {
    for (n, full) in found {
        match sys::appx_remove(full) {
            Ok(_) => say!("OK: {}", n),
            Err(err) => ctx.fail(n, err),
        }
        out::step();
    }
}

fn phase3(ctx: &mut Ctx) -> Result<()> {
    let keep = ctx.profile.startup.keep.clone();
    let plan = startup_plan(&keep);
    say!(
        "Inicio (se conservan: {})",
        if keep.is_empty() {
            "ninguno".to_string()
        } else {
            keep.join(", ")
        }
    );
    if plan.is_empty() {
        say!("  (no hay programas de inicio en las claves Run)");
    }
    for e in &plan {
        say!(
            "  {:<30} {}",
            e.name,
            if e.off { "ya desactivado" } else { "ACTIVO" }
        );
    }
    let pend: Vec<StartupEntry> = plan.iter().filter(|e| !e.off).cloned().collect();

    let admin = sys::is_admin();
    let found = match find_appx(&ctx.profile.appx.remove) {
        Ok(f) => f,
        Err(e) => {
            ctx.fail("consultar apps", e);
            vec![]
        }
    };
    say!("Apps a quitar:");
    if !admin {
        say!("  (sin administrador solo se ven las del usuario actual)");
    }
    if found.is_empty() {
        say!("  (ninguna instalada)");
    }
    for (n, _) in &found {
        say!("  {}", n);
    }
    if ctx.audit {
        return Ok(());
    }

    if !pend.is_empty()
        && ctx.confirm(&format!(
            "Desactivar {} programas de inicio? (reversible)",
            pend.len()
        ))
    {
        disable_startup(ctx, &pend);
    }
    if !found.is_empty()
        && ctx.confirm(&format!(
            "Quitar {} paquetes de Microsoft? (NO se revierte con el respaldo)",
            found.len()
        ))
    {
        remove_appx(ctx, &found);
    }
    Ok(())
}

// ---------- Fase 5: limpieza ----------

/// Borra el contenido de `p` salvo las entradas que contengan alguna ruta protegida.
fn clean_dir(p: &Path, protect: &[PathBuf]) -> usize {
    let canon = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let lower = |p: &Path| PathBuf::from(canon(p).to_string_lossy().to_lowercase());
    let protect: Vec<PathBuf> = protect.iter().map(|x| lower(x)).collect();
    let mut n = 0;
    if let Ok(rd) = fs::read_dir(p) {
        for e in rd.flatten() {
            let path = e.path();
            let here = lower(&path);
            if protect.iter().any(|x| x.starts_with(&here)) {
                continue;
            }
            let r = if path.is_dir() {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
            if r.is_ok() {
                n += 1;
            }
        }
    }
    n
}

/// Que partes de la limpieza ejecutar.
#[derive(Clone, Copy, Debug)]
pub struct CleanOpts {
    pub temp: bool,
    pub dism: bool,
    pub trim: bool,
}

impl CleanOpts {
    pub const ALL: CleanOpts = CleanOpts {
        temp: true,
        dism: true,
        trim: true,
    };

    pub fn count(&self) -> usize {
        self.temp as usize + self.dism as usize + self.trim as usize
    }
}

pub fn clean_system(ctx: &mut Ctx, o: CleanOpts) {
    if o.temp {
        let mut dirs: Vec<PathBuf> = vec![];
        if let Some(t) = std::env::var_os("TEMP") {
            dirs.push(PathBuf::from(t));
        }
        if let Some(r) = std::env::var_os("SystemRoot") {
            dirs.push(PathBuf::from(r).join("Temp"));
        }
        // Nunca borrar el propio programa ni sus respaldos (p. ej. si se ejecuta desde %TEMP%).
        let mut protect = vec![backup_dir(), fallback_backup_dir()];
        protect.extend(std::env::current_exe());
        for d in dirs {
            let n = clean_dir(&d, &protect);
            say!("Temporales limpiados en {} ({} elementos)", d.display(), n);
        }
        out::step();
    }
    if o.dism {
        say!("DISM StartComponentCleanup (espera, puede tardar varios minutos)...");
        match sys::run(
            "dism.exe",
            &["/Online", "/Cleanup-Image", "/StartComponentCleanup"],
        ) {
            Ok((true, _)) => say!("DISM terminado."),
            Ok((false, out)) => ctx.fail("DISM", out.trim()),
            Err(e) => ctx.fail("ejecutar DISM", e),
        }
        out::step();
    }
    if o.trim {
        match sys::trim_volumes() {
            Ok(s) => s.lines().for_each(|l| say!("TRIM {}", l.trim())),
            Err(e) => say!("TRIM omitido: {e}"),
        }
        out::step();
    }
}

fn phase5(ctx: &mut Ctx) -> Result<()> {
    say!("Borra temporales, ejecuta DISM StartComponentCleanup (varios minutos) y hace TRIM.");
    say!("NO se revierte.");
    if ctx.audit {
        return Ok(());
    }
    if !ctx.confirm("Ejecutar la limpieza?") {
        say!("Fase omitida.");
        return Ok(());
    }
    clean_system(ctx, CleanOpts::ALL);
    Ok(())
}

// ---------- Fase 6: Defender ----------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DefState {
    Done,
    Pending,
    Missing,
}

/// Estado de cada carpeta deseada: ya excluida, pendiente o inexistente.
pub fn defender_status(wanted: &[String]) -> Vec<(String, DefState)> {
    let current: Vec<String> = sys::defender_exclusions()
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    wanted
        .iter()
        .map(|p| {
            let st = if current.contains(&p.to_ascii_lowercase()) {
                DefState::Done
            } else if !Path::new(p).exists() {
                DefState::Missing
            } else {
                DefState::Pending
            };
            (p.clone(), st)
        })
        .collect()
}

pub fn add_defender(ctx: &mut Ctx, paths: &[String]) {
    for p in paths {
        match sys::defender_add(p) {
            Ok(_) => {
                ctx.backups.push(Backup::Defender {
                    path: p.clone(),
                    label: format!("Exclusion de Defender: {}", p),
                });
                say!("OK: {}", p);
            }
            Err(e) => ctx.fail(p, e),
        }
        out::step();
    }
}

fn phase6(ctx: &mut Ctx) -> Result<()> {
    let wanted = ctx.profile.defender.exclusions.clone();
    if wanted.is_empty() {
        say!("Sin carpetas definidas. Usa --defender-path \"D:\\Unity\" o edita [defender] en el perfil.");
        say!("Solo excluye carpetas de confianza: dejan de escanearse.");
        return Ok(());
    }
    let mut todo = vec![];
    for (p, st) in defender_status(&wanted) {
        match st {
            DefState::Done => say!("  [ OK ] ya excluida: {}", p),
            DefState::Missing => say!("  [ -- ] no existe, se omite: {}", p),
            DefState::Pending => {
                say!("  [PEND] {}", p);
                todo.push(p);
            }
        }
    }
    if ctx.audit || todo.is_empty() {
        return Ok(());
    }
    if !ctx.confirm(&format!(
        "Excluir {} carpetas del escaneo de Defender?",
        todo.len()
    )) {
        say!("Fase omitida.");
        return Ok(());
    }
    add_defender(ctx, &todo);
    Ok(())
}

// ---------- Fase 7: WSL ----------

/// Devuelve el contenido de .wslconfig con `memory=NGB` dentro de [wsl2].
pub fn apply_wsl_memory(existing: &str, gb: u32) -> String {
    let line = format!("memory={}GB", gb);
    // Con BOM la primera seccion no se reconoceria y se duplicaria.
    let existing = existing.trim_start_matches('\u{feff}');
    let mut out: Vec<String> = vec![];
    let mut section = String::new();
    let mut replaced = false;
    for l in existing.lines() {
        let t = l.trim();
        if t.starts_with('[') && t.ends_with(']') {
            section = t.to_ascii_lowercase();
        }
        if section == "[wsl2]"
            && t.to_ascii_lowercase()
                .replace(' ', "")
                .starts_with("memory=")
        {
            if !replaced {
                out.push(line.clone());
                replaced = true;
            }
            continue;
        }
        out.push(l.to_string());
    }
    if !replaced {
        if let Some(idx) = out
            .iter()
            .position(|l| l.trim().eq_ignore_ascii_case("[wsl2]"))
        {
            out.insert(idx + 1, line);
        } else {
            if out.last().map(|l| !l.trim().is_empty()).unwrap_or(false) {
                out.push(String::new());
            }
            out.push("[wsl2]".to_string());
            out.push(line);
        }
    }
    out.join("\r\n") + "\r\n"
}

pub fn wsl_config_path() -> Result<PathBuf> {
    let profile_dir =
        std::env::var("USERPROFILE").map_err(|_| anyhow!("no se encontro USERPROFILE"))?;
    Ok(PathBuf::from(profile_dir).join(".wslconfig"))
}

/// Valor actual de `memory=` en [wsl2], si existe.
pub fn wsl_current_memory() -> Option<String> {
    let text = fs::read_to_string(wsl_config_path().ok()?).ok()?;
    let mut in_wsl2 = false;
    for l in text.trim_start_matches('\u{feff}').lines() {
        let t = l.trim();
        if t.starts_with('[') && t.ends_with(']') {
            in_wsl2 = t.eq_ignore_ascii_case("[wsl2]");
        } else if in_wsl2 {
            let c = t.replace(' ', "");
            if let Some(v) = c.to_ascii_lowercase().strip_prefix("memory=") {
                return Some(v.to_uppercase());
            }
        }
    }
    None
}

pub fn apply_wsl(ctx: &mut Ctx, gb: u32) -> Result<()> {
    let file = wsl_config_path()?;
    let existed = file.exists();
    let mut bak_path: Option<String> = None;
    let mut text = String::new();
    if existed {
        let bak = PathBuf::from(format!("{}.bak_{}", file.display(), now_secs()));
        fs::copy(&file, &bak).context("no se pudo copiar .wslconfig")?;
        bak_path = Some(bak.display().to_string());
        // Si no se puede leer (p. ej. UTF-16) no se sobrescribe.
        text = fs::read_to_string(&file)
            .context("no se pudo leer .wslconfig (debe estar en UTF-8); no se cambio")?;
    }
    fs::write(&file, apply_wsl_memory(&text, gb)).context("no se pudo escribir .wslconfig")?;
    ctx.backups.push(Backup::File {
        path: file.display().to_string(),
        existed,
        bak_path,
        label: format!("Archivo {}", file.display()),
    });
    say!("memory={}GB escrito en {}", gb, file.display());
    say!("Ejecuta 'wsl --shutdown' y reinicia Docker Desktop para que aplique.");
    out::step();
    Ok(())
}

fn phase7(ctx: &mut Ctx) -> Result<()> {
    let gb = ctx.profile.wsl.memory_gb;
    if gb == 0 {
        say!("Sin limite definido. Usa --wsl-memory-gb 6 (base: la mitad de tu RAM) o edita [wsl] en el perfil.");
        return Ok(());
    }
    say!(
        "Se escribira memory={}GB en {}",
        gb,
        wsl_config_path()?.display()
    );
    if ctx.audit {
        return Ok(());
    }
    if !ctx.confirm("Aplicar?") {
        say!("Fase omitida.");
        return Ok(());
    }
    if let Err(e) = apply_wsl(ctx, gb) {
        ctx.fail(".wslconfig", e);
    }
    Ok(())
}

// ---------- Navegadores ----------

/// Estado de un navegador instalado.
#[derive(Clone)]
pub struct BrowserState {
    pub info: browser::Installed,
    /// Directivas, en el mismo orden que `browser::Kind::tweaks`.
    pub rows: Vec<Row>,
    /// Flags ya activos, en el mismo orden que `browser::FLAGS`.
    pub flags: Vec<bool>,
    pub running: bool,
}

pub fn scan_browsers() -> Vec<BrowserState> {
    browser::detect()
        .into_iter()
        .map(|info| {
            let kind = browser::kind(info.id).expect("navegador del catalogo");
            BrowserState {
                rows: kind
                    .tweaks()
                    .filter_map(|t| browser::reg_item(kind, t))
                    .map(reg_row)
                    .collect(),
                flags: browser::active_flags(&info),
                running: browser::is_running(&info.user_data),
                info,
            }
        })
        .collect()
}

/// Lo elegido para un navegador.
#[derive(Clone)]
pub struct BrowserPlan {
    pub info: browser::Installed,
    pub rows: Vec<Row>,
    pub flags: Vec<&'static browser::Flag>,
    /// Cerrarlo si esta abierto: los flags solo se pueden escribir con el navegador cerrado.
    pub close: bool,
}

impl BrowserPlan {
    /// Lo marcado por `rows` y `flags` (en paralelo a `BrowserState`). None si no hay nada pendiente.
    pub fn select(
        state: &BrowserState,
        rows: &[bool],
        flags: &[bool],
        close: bool,
    ) -> Option<BrowserPlan> {
        let plan = BrowserPlan {
            info: state.info.clone(),
            rows: state
                .rows
                .iter()
                .zip(rows)
                .filter(|(r, on)| **on && r.st == St::Pending)
                .map(|(r, _)| r.clone())
                .collect(),
            flags: browser::FLAGS
                .iter()
                .zip(flags)
                .zip(&state.flags)
                .filter(|((_, on), active)| **on && !**active)
                .map(|((f, _), _)| f)
                .collect(),
            close,
        };
        (!plan.rows.is_empty() || !plan.flags.is_empty()).then_some(plan)
    }

    pub fn steps(&self) -> usize {
        self.rows.len() + self.flags.len()
    }
}

/// Seleccion recomendada de un navegador: (directivas, flags).
pub fn recommended_browser(state: &BrowserState) -> (Vec<bool>, Vec<bool>) {
    let kind = browser::kind(state.info.id).expect("navegador del catalogo");
    (
        kind.tweaks()
            .zip(&state.rows)
            .map(|(t, r)| t.recommended && r.st == St::Pending)
            .collect(),
        browser::FLAGS
            .iter()
            .zip(&state.flags)
            .map(|(f, active)| f.recommended && !active)
            .collect(),
    )
}

fn apply_flags(ctx: &mut Ctx, p: &BrowserPlan) {
    let names: Vec<&str> = p.flags.iter().map(|f| f.id).collect();
    let add: Vec<String> = p.flags.iter().map(|f| f.entry.to_string()).collect();
    let state = p.info.local_state();
    let closed = if p.close && browser::is_running(&p.info.user_data) {
        say!("Cerrando {}...", p.info.name);
        browser::close(&p.info)
    } else {
        Ok(())
    };
    match closed.and_then(|_| browser::write_flags(&state, &names, &add)) {
        Ok(previous) => {
            ctx.backups.push(Backup::Flags {
                path: state.display().to_string(),
                names: names.iter().map(|n| n.to_string()).collect(),
                previous,
                label: format!("Flags de {}: {}", p.info.name, names.join(", ")),
            });
            for f in &p.flags {
                say!("OK: {}: {}", p.info.name, f.desc);
                out::step();
            }
        }
        Err(e) => {
            ctx.fail(&format!("flags de {}", p.info.name), e);
            p.flags.iter().for_each(|_| out::step());
        }
    }
}

pub fn apply_browsers(ctx: &mut Ctx, plans: &[BrowserPlan]) {
    for p in plans {
        say!("--- {} ---", p.info.name);
        apply_rows(ctx, &p.rows);
        if !p.flags.is_empty() {
            apply_flags(ctx, p);
        }
    }
}

// ---------- Plan de energia ----------

pub fn apply_power(ctx: &mut Ctx) {
    match power::enable() {
        Ok((previous, created)) => {
            ctx.backups.push(Backup::Power {
                previous,
                created,
                label: "Plan de energia: Maximo rendimiento".into(),
            });
            say!("OK: plan Maximo rendimiento activado");
        }
        Err(e) => ctx.fail("activar Maximo rendimiento", e),
    }
    out::step();
}

// ---------- Escaneo y plan (para la interfaz grafica) ----------

/// Estado actual de todo lo que el perfil puede cambiar.
pub struct Scan {
    pub admin: bool,
    pub p2: Vec<Row>,
    pub p4: Vec<Row>,
    pub startup: Vec<StartupEntry>,
    pub appx: Vec<(String, String)>,
    pub appx_error: Option<String>,
    pub defender: Vec<(String, DefState)>,
    pub wsl_memory: Option<String>,
    pub browsers: Vec<BrowserState>,
    /// None si Windows no permite consultar los planes de energia.
    pub power: Option<power::State>,
}

pub fn scan(p: &Profile, extra_defender: &[String]) -> Scan {
    let (appx, appx_error) = match find_appx(&p.appx.remove) {
        Ok(a) => (a, None),
        Err(e) => (vec![], Some(e.to_string())),
    };
    let mut wanted = p.defender.exclusions.clone();
    for e in extra_defender {
        if !wanted.iter().any(|w| w.eq_ignore_ascii_case(e)) {
            wanted.push(e.clone());
        }
    }
    Scan {
        admin: sys::is_admin(),
        p2: collect_rows(p, 2),
        p4: collect_rows(p, 4),
        startup: startup_plan(&p.startup.keep),
        appx,
        appx_error,
        defender: defender_status(&wanted),
        wsl_memory: wsl_current_memory(),
        browsers: scan_browsers(),
        power: power::query().ok(),
    }
}

/// Lo que el usuario eligio hacer.
#[derive(Default, Clone)]
pub struct Plan {
    pub restore_point: bool,
    pub rows2: Vec<Row>,
    pub startup: Vec<StartupEntry>,
    pub rows4: Vec<Row>,
    pub appx: Vec<(String, String)>,
    pub defender: Vec<String>,
    pub wsl_gb: Option<u32>,
    pub clean: Option<CleanOpts>,
    pub browsers: Vec<BrowserPlan>,
    pub power: bool,
}

impl Plan {
    /// Elementos que mueven la barra de progreso.
    pub fn steps(&self) -> usize {
        self.restore_point as usize
            + self.rows2.len()
            + self.startup.len()
            + self.rows4.len()
            + self.appx.len()
            + self.defender.len()
            + self.wsl_gb.is_some() as usize
            + self.clean.map(|c| c.count()).unwrap_or(0)
            + self.browsers.iter().map(|b| b.steps()).sum::<usize>()
            + self.power as usize
    }

    /// Cambios que NO se pueden deshacer con un respaldo.
    pub fn irreversible(&self) -> usize {
        self.appx.len() + self.clean.map(|c| c.count()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.steps() == 0
    }

    pub fn needs_admin(&self) -> bool {
        let rows = |r: &[Row]| {
            r.iter().any(|r| match &r.item {
                Item::Reg(i, _) => key_needs_admin(&i.hive, &i.path),
                _ => true,
            })
        };
        self.restore_point
            || rows(&self.rows2)
            || rows(&self.rows4)
            || self
                .startup
                .iter()
                .any(|e| key_needs_admin(e.hive, e.approved))
            || !self.appx.is_empty()
            || !self.defender.is_empty()
            || self.clean.is_some()
            || self.browsers.iter().any(|b| !b.rows.is_empty())
            || self.power
    }
}

/// Ejecuta el plan en orden, guardando un respaldo por fase.
pub fn run_plan(ctx: &mut Ctx, plan: &Plan) {
    if plan.restore_point {
        say!("\n===== Punto de restauracion =====");
        create_restore_point(ctx);
    }
    if !plan.rows2.is_empty() {
        say!("\n===== Privacidad, servicios y tareas =====");
        apply_rows(ctx, &plan.rows2);
        ctx.save_backup("fase2");
    }
    if !plan.startup.is_empty() {
        say!("\n===== Programas de inicio =====");
        disable_startup(ctx, &plan.startup);
        ctx.save_backup("fase3");
    }
    if !plan.rows4.is_empty() {
        say!("\n===== Interfaz y rendimiento =====");
        apply_rows(ctx, &plan.rows4);
        ctx.save_backup("fase4");
    }
    if !plan.defender.is_empty() {
        say!("\n===== Exclusiones de Defender =====");
        add_defender(ctx, &plan.defender);
        ctx.save_backup("fase6");
    }
    if let Some(gb) = plan.wsl_gb {
        say!("\n===== Limite de RAM para WSL2 =====");
        if let Err(e) = apply_wsl(ctx, gb) {
            ctx.fail(".wslconfig", e);
        }
        ctx.save_backup("fase7");
    }
    if !plan.browsers.is_empty() {
        say!("\n===== Navegadores =====");
        apply_browsers(ctx, &plan.browsers);
        ctx.save_backup("fase8");
    }
    if plan.power {
        say!("\n===== Plan de energia =====");
        apply_power(ctx);
        ctx.save_backup("fase9");
    }
    if !plan.appx.is_empty() {
        say!("\n===== Apps de Microsoft =====");
        remove_appx(ctx, &plan.appx);
    }
    if let Some(c) = plan.clean {
        say!("\n===== Limpieza =====");
        clean_system(ctx, c);
    }
}

// ---------- Respaldos existentes ----------

pub struct BackupInfo {
    pub path: PathBuf,
    pub tag: String,
    pub stamp: u64,
    pub labels: Vec<String>,
    pub needs_admin: bool,
}

/// Respaldos guardados, del mas reciente al mas antiguo.
pub fn list_backups() -> Vec<BackupInfo> {
    let mut v = vec![];
    for dir in [backup_dir(), fallback_backup_dir()] {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            let name = path.file_name().map(|n| n.to_string_lossy().to_string());
            let Some(name) = name else { continue };
            let Some(stem) = name
                .strip_prefix("backup_")
                .and_then(|n| n.strip_suffix(".json"))
            else {
                continue;
            };
            let mut parts = stem.split('_');
            let tag = parts.next().unwrap_or("").to_string();
            let stamp = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            let Some(entries) = path.to_str().and_then(|p| read_backup(p).ok()) else {
                continue;
            };
            v.push(BackupInfo {
                tag,
                stamp,
                labels: entries.iter().map(|b| b.label().to_string()).collect(),
                needs_admin: backup_needs_admin(&entries),
                path,
            });
        }
    }
    v.sort_by_key(|b| std::cmp::Reverse(b.stamp));
    v
}

pub fn elapsed_since(stamp: u64) -> String {
    let d = now_secs().saturating_sub(stamp);
    match d {
        0..=59 => "hace un momento".into(),
        60..=3599 => format!("hace {} min", d / 60),
        3600..=86399 => format!("hace {} h", d / 3600),
        _ => format!("hace {} dias", d / 86400),
    }
}

// ---------- Ejecucion de fases ----------

pub fn run_phase(ctx: &mut Ctx, n: u8) -> Result<()> {
    let name = PHASES
        .iter()
        .find(|p| p.0 == n)
        .map(|p| p.1)
        .ok_or_else(|| anyhow!("fase invalida: {n} (usa 1 a 7)"))?;
    say!("\n===== FASE {}: {} =====", n, name);
    match n {
        1 => phase1(ctx)?,
        2 | 4 => items_phase(ctx, n)?,
        3 => phase3(ctx)?,
        5 => phase5(ctx)?,
        6 => phase6(ctx)?,
        7 => phase7(ctx)?,
        _ => {}
    }
    ctx.save_backup(&format!("fase{}", n));
    Ok(())
}

// ---------- Permisos ----------

/// HKCU se puede escribir sin administrador, salvo las ramas de directivas (Policies).
fn key_needs_admin(hive: &str, path: &str) -> bool {
    !hive.eq_ignore_ascii_case("HKCU") || path.to_ascii_lowercase().contains("\\policies\\")
}

/// true si aplicar esas fases requiere elevar. Evita pedir UAC cuando no hace falta: al elevar
/// con otra cuenta, HKCU y .wslconfig serian los del administrador.
pub fn apply_needs_admin(p: &Profile, phases: &[u8]) -> bool {
    phases.iter().any(|n| match n {
        2 | 4 => {
            p.reg
                .iter()
                .any(|r| r.phase == *n && key_needs_admin(&r.hive, &r.path))
                || p.service.iter().any(|s| s.phase == *n)
                || p.task.iter().any(|t| t.phase == *n)
        }
        7 => false,
        _ => true,
    })
}

pub fn backup_needs_admin(entries: &[Backup]) -> bool {
    entries.iter().any(|b| match b {
        Backup::Reg { hive, path, .. } | Backup::Startup { hive, path, .. } => {
            key_needs_admin(hive, path)
        }
        Backup::File { .. } | Backup::Flags { .. } => false,
        _ => true,
    })
}

// ---------- Reversion ----------

pub fn read_backup(file: &str) -> Result<Vec<Backup>> {
    let text = fs::read_to_string(file).with_context(|| format!("no se pudo leer {file}"))?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).context("respaldo invalido")
}

pub fn revert(file: &str) -> Result<()> {
    let entries = read_backup(file)?;
    let mut failed = 0;
    for b in entries.iter().rev() {
        let res: Result<()> = match b {
            Backup::Reg {
                hive,
                path,
                name,
                existed,
                old,
                ..
            } => match (existed, old) {
                (true, Some(v)) => sys::reg_set(hive, path, name, v),
                _ => sys::reg_delete(hive, path, name),
            },
            Backup::Service {
                name,
                old_start,
                delayed,
                ..
            } => sys::service_set_start(name, *old_start, *delayed),
            Backup::Task { path, name, .. } => sys::task_set(path, name, true),
            Backup::Startup {
                hive,
                path,
                name,
                existed,
                old,
                ..
            } => match (existed, old) {
                (true, Some(bytes)) => sys::reg_set_bin(hive, path, name, bytes),
                _ => sys::reg_delete(hive, path, name),
            },
            Backup::Defender { path, .. } => sys::defender_remove(path),
            Backup::File {
                path,
                existed,
                bak_path,
                ..
            } => match (existed, bak_path) {
                (true, Some(bak)) => fs::copy(bak, path).map(|_| ()).map_err(anyhow::Error::from),
                _ => fs::remove_file(path).map_err(anyhow::Error::from),
            },
            Backup::Flags {
                path,
                names,
                previous,
                ..
            } => {
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                browser::write_flags(Path::new(path), &names, previous).map(|_| ())
            }
            Backup::Power {
                previous, created, ..
            } => power::restore(previous, *created),
        };
        match res {
            Ok(_) => say!("Revertido: {}", b.label()),
            Err(e) => {
                failed += 1;
                say!("FALLO al revertir {}: {}", b.label(), e);
            }
        }
    }
    if failed > 0 {
        return Err(anyhow!("{failed} cambios no se pudieron revertir"));
    }
    say!("Listo. Reinicia para que todo vuelva a su estado.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denied_policy_keys_are_warnings_not_failures() {
        let p = crate::profile::load(Some("default")).unwrap();
        let widgets = collect_rows(&p, 4)
            .into_iter()
            .find(|r| r.desc.contains("Widgets"))
            .expect("el perfil trae el ajuste de Widgets");
        assert!(protected_by_windows(
            &widgets,
            "Acceso denegado. (os error 5)"
        ));
        assert!(!protected_by_windows(&widgets, "otro error"));
        // Una clave de usuario nunca se considera protegida.
        let hkcu = collect_rows(&p, 4).into_iter().find(|r| match &r.item {
            Item::Reg(i, _) => i.hive.eq_ignore_ascii_case("HKCU"),
            _ => false,
        });
        if let Some(r) = hkcu {
            assert!(!protected_by_windows(&r, "os error 5"));
        }
    }

    #[test]
    fn yes_answers() {
        assert!(is_yes("s\n"));
        assert!(is_yes(" SI "));
        assert!(is_yes("Yes"));
        assert!(!is_yes(""));
        assert!(!is_yes("no"));
    }

    #[test]
    fn startup_off_detection() {
        assert!(is_startup_off(&Some(vec![3, 0, 0, 0])));
        assert!(!is_startup_off(&Some(vec![2, 0, 0, 0])));
        assert!(!is_startup_off(&Some(vec![6, 0, 0, 0])));
        assert!(!is_startup_off(&None));
    }

    #[test]
    fn wsl_config_new_file() {
        let s = apply_wsl_memory("", 6);
        assert_eq!(s, "[wsl2]\r\nmemory=6GB\r\n");
    }

    #[test]
    fn wsl_config_replaces_existing_memory_only_in_wsl2() {
        let src = "[wsl2]\nmemory=16GB\nprocessors=4\n[experimental]\nmemory=1\n";
        let s = apply_wsl_memory(src, 8);
        assert!(s.contains("memory=8GB"));
        assert!(!s.contains("memory=16GB"));
        assert!(s.contains("processors=4"));
        assert!(s.contains("[experimental]\r\nmemory=1"));
    }

    #[test]
    fn wsl_config_inserts_into_existing_section() {
        let s = apply_wsl_memory("[wsl2]\nprocessors=4\n", 4);
        assert!(s.starts_with("[wsl2]\r\nmemory=4GB\r\n"));
    }

    #[test]
    fn backup_roundtrip_json() {
        let b = vec![
            Backup::Reg {
                hive: "HKCU".into(),
                path: "Software\\X".into(),
                name: "A".into(),
                existed: true,
                old: Some(RegValue::Dword(1)),
                label: "x".into(),
            },
            Backup::Startup {
                hive: "HKCU".into(),
                path: "p".into(),
                name: "n".into(),
                existed: false,
                old: None,
                label: "y".into(),
            },
        ];
        let json = serde_json::to_string(&b).unwrap();
        let back: Vec<Backup> = serde_json::from_str(&json).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].label(), "x");
    }

    #[test]
    fn wsl_config_with_bom_does_not_duplicate_section() {
        let s = apply_wsl_memory("\u{feff}[wsl2]\nmemory=2GB\n", 6);
        assert_eq!(s, "[wsl2]\r\nmemory=6GB\r\n");
    }

    #[test]
    fn old_service_backup_without_delayed_still_loads() {
        let json = r#"[{"type":"Service","name":"X","old_start":2,"label":"x"}]"#;
        let b: Vec<Backup> = serde_json::from_str(json).unwrap();
        assert!(matches!(b[0], Backup::Service { delayed: false, .. }));
    }

    #[test]
    fn admin_only_when_needed() {
        let p = crate::profile::load(None).unwrap();
        for n in 1..=6 {
            assert!(apply_needs_admin(&p, &[n]), "fase {n}");
        }
        assert!(!apply_needs_admin(&p, &[7]));
        assert!(!key_needs_admin("HKCU", r"Software\Microsoft\GameBar"));
        assert!(key_needs_admin("HKCU", r"Software\Policies\Microsoft\X"));
        assert!(key_needs_admin("HKLM", r"SOFTWARE\X"));
    }

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("winlite-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn clean_dir_keeps_program_and_backups() {
        let root = scratch("clean");
        fs::create_dir_all(root.join("app/backups")).unwrap();
        fs::write(root.join("app/backups/b.json"), "[]").unwrap();
        fs::create_dir_all(root.join("basura")).unwrap();
        fs::write(root.join("x.tmp"), "x").unwrap();
        let n = clean_dir(&root, &[root.join("APP/backups")]);
        assert_eq!(n, 2);
        assert!(root.join("app/backups/b.json").exists());
        assert!(!root.join("basura").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn backups_are_never_overwritten() {
        let d = scratch("bak");
        let a = write_backup(&d, "t", "1").unwrap();
        let b = write_backup(&d, "t", "2").unwrap();
        assert_ne!(a, b);
        assert_eq!(fs::read_to_string(a).unwrap(), "1");
        fs::remove_dir_all(&d).unwrap();
    }

    /// Aplica y revierte de verdad en una clave HKCU desechable.
    #[cfg(windows)]
    #[test]
    fn registry_apply_and_revert_roundtrip() {
        let key = format!(r"Software\winlite-test-{}", std::process::id());
        let toml = format!(
            r#"
name = "t"
[[reg]]
phase = 4
desc = "existente"
hive = "HKCU"
path = '{key}'
name = "A"
value = 1
[[reg]]
phase = 4
desc = "nuevo"
hive = "HKCU"
path = '{key}'
name = "B"
value = "0"
"#
        );
        sys::reg_set("HKCU", &key, "A", &RegValue::Dword(7)).unwrap();
        let p = crate::profile::parse(&toml).unwrap();
        assert!(!apply_needs_admin(&p, &[4]));

        let mut audit = Ctx::new(p.clone(), true, true);
        run_phase(&mut audit, 4).unwrap();
        assert_eq!(sys::reg_get("HKCU", &key, "A"), Some(RegValue::Dword(7)));
        assert!(audit.last_backup.is_none());

        let mut ctx = Ctx::new(p.clone(), false, true);
        run_phase(&mut ctx, 4).unwrap();
        assert_eq!(ctx.failures, 0);
        assert_eq!(sys::reg_get("HKCU", &key, "A"), Some(RegValue::Dword(1)));
        assert_eq!(
            sys::reg_get("HKCU", &key, "B"),
            Some(RegValue::Str("0".into()))
        );
        let file = ctx.last_backup.expect("respaldo");

        let mut again = Ctx::new(p, false, true);
        run_phase(&mut again, 4).unwrap();
        assert!(again.last_backup.is_none(), "repetir no debe cambiar nada");

        revert(file.to_str().unwrap()).unwrap();
        assert_eq!(sys::reg_get("HKCU", &key, "A"), Some(RegValue::Dword(7)));
        assert_eq!(sys::reg_get("HKCU", &key, "B"), None);
        fs::remove_file(file).unwrap();
        winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .delete_subkey_all(&key)
            .unwrap();
    }

    /// El formato binario de "inicio desactivado" se escribe y se revierte.
    #[cfg(windows)]
    #[test]
    fn startup_revert_restores_bytes() {
        let key = format!(r"Software\winlite-test-startup-{}", std::process::id());
        let old = vec![2u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        sys::reg_set_bin("HKCU", &key, "app", &STARTUP_DISABLED).unwrap();
        let entry = Backup::Startup {
            hive: "HKCU".into(),
            path: key.clone(),
            name: "app".into(),
            existed: true,
            old: Some(old.clone()),
            label: "app".into(),
        };
        let d = scratch("startup");
        let f = write_backup(&d, "t", &serde_json::to_string(&vec![entry]).unwrap()).unwrap();
        revert(f.to_str().unwrap()).unwrap();
        assert_eq!(sys::reg_get_bin("HKCU", &key, "app"), Some(old));
        winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .delete_subkey_all(&key)
            .unwrap();
        fs::remove_dir_all(&d).unwrap();
    }

    /// Lo mismo que hace el boton "Aplicar": ejecuta un plan, cuenta los pasos y se puede revertir.
    #[cfg(windows)]
    #[test]
    fn run_plan_applies_counts_steps_and_reverts() {
        use std::sync::mpsc;
        let key = format!(r"Software\winlite-test-plan-{}", std::process::id());
        let row = |name: &str, desc: &str, cur: Option<RegValue>| {
            let item = RegItem {
                phase: 4,
                desc: desc.into(),
                hive: "HKCU".into(),
                path: key.clone(),
                name: name.into(),
                value: RegValue::Dword(1),
            };
            Row {
                st: St::Pending,
                cur: "x".into(),
                desc: desc.into(),
                item: Item::Reg(item, cur),
            }
        };
        sys::reg_set("HKCU", &key, "Viejo", &RegValue::Dword(9)).unwrap();
        let app = format!("app-{}", std::process::id());
        let startup_key: &'static str = Box::leak(format!("{key}\\Approved").into_boxed_str());
        let plan = Plan {
            rows4: vec![
                row("Viejo", "existente", Some(RegValue::Dword(9))),
                row("Nuevo", "nuevo", None),
            ],
            startup: vec![StartupEntry {
                hive: "HKCU",
                approved: startup_key,
                name: app.clone(),
                old: None,
                off: false,
            }],
            ..Plan::default()
        };
        assert!(!plan.needs_admin());
        assert_eq!((plan.steps(), plan.irreversible()), (3, 0));

        let (tx, rx) = mpsc::channel();
        crate::out::set_sink(Some(tx));
        let mut ctx = Ctx::new(crate::profile::load(None).unwrap(), false, true);
        run_plan(&mut ctx, &plan);
        crate::out::set_sink(None);
        let events: Vec<_> = rx.try_iter().collect();
        let steps = events
            .iter()
            .filter(|e| matches!(e, crate::out::Event::Step))
            .count();
        assert_eq!(
            steps,
            plan.steps(),
            "la barra de progreso debe llegar justo al 100 %"
        );
        assert_eq!(ctx.failures, 0);
        assert_eq!(
            sys::reg_get("HKCU", &key, "Viejo"),
            Some(RegValue::Dword(1))
        );
        assert_eq!(
            sys::reg_get("HKCU", &key, "Nuevo"),
            Some(RegValue::Dword(1))
        );
        assert_eq!(
            sys::reg_get_bin("HKCU", startup_key, &app),
            Some(STARTUP_DISABLED.to_vec())
        );

        // Hay un respaldo por fase y revertirlos todo deja la clave como estaba.
        let found: Vec<_> = list_backups()
            .into_iter()
            .filter(|b| {
                b.labels
                    .iter()
                    .any(|l| l.contains(&key) || l.contains(&app))
            })
            .collect();
        assert_eq!(found.len(), 2, "respaldos de las fases 3 y 4");
        for b in &found {
            assert!(!b.needs_admin);
            revert(b.path.to_str().unwrap()).unwrap();
            fs::remove_file(&b.path).unwrap();
        }
        assert_eq!(
            sys::reg_get("HKCU", &key, "Viejo"),
            Some(RegValue::Dword(9))
        );
        assert_eq!(sys::reg_get("HKCU", &key, "Nuevo"), None);
        assert_eq!(sys::reg_get_bin("HKCU", startup_key, &app), None);
        winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .delete_subkey_all(&key)
            .unwrap();
    }

    /// Solo lectura: el escaneo del sistema real no falla y es coherente con el perfil.
    #[cfg(windows)]
    #[test]
    fn scan_reads_the_real_system() {
        let p = crate::profile::load(None).unwrap();
        let s = scan(&p, &[]);
        assert_eq!(
            s.p2.len(),
            p.reg.iter().filter(|r| r.phase == 2).count()
                + p.service.iter().filter(|r| r.phase == 2).count()
                + p.task.iter().filter(|r| r.phase == 2).count()
        );
        assert_eq!(s.p4.len(), p.reg.iter().filter(|r| r.phase == 4).count());
        assert!(s.appx_error.is_none() || !s.admin);
    }
}
