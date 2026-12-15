//! Logica de auditoria, aplicacion y reversion por fases.
use crate::profile::{Profile, RegItem, RegValue, ServiceItem, TaskItem, PHASES};
use crate::sys;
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
}

impl Backup {
    fn label(&self) -> &str {
        match self {
            Backup::Reg { label, .. }
            | Backup::Service { label, .. }
            | Backup::Task { label, .. }
            | Backup::Startup { label, .. }
            | Backup::Defender { label, .. }
            | Backup::File { label, .. } => label,
        }
    }
}

fn backup_dir() -> PathBuf {
    let base = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("backups")
}

/// Carpeta alternativa si no se puede escribir junto al .exe (USB protegido, Archivos de programa...).
fn fallback_backup_dir() -> PathBuf {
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

    fn fail(&mut self, what: &str, e: impl std::fmt::Display) {
        self.failures += 1;
        println!("FALLO: {} -> {}", what, e);
    }

    fn confirm(&self, msg: &str) -> bool {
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

    fn save_backup(&mut self, tag: &str) {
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
                println!("Respaldo guardado: {}", file.display());
                println!("Para revertir: winlite revert \"{}\"", file.display());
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
enum St {
    Applied,
    Pending,
    Missing,
}

enum Item {
    Reg(RegItem, Option<RegValue>),
    Svc(ServiceItem, u32),
    Task(TaskItem),
}

struct Row {
    st: St,
    cur: String,
    desc: String,
    item: Item,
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
    println!("  {} {}  ({})", tag, desc, cur);
}

fn collect_rows(p: &Profile, phase: u8) -> Vec<Row> {
    let mut rows = vec![];
    for i in p.reg.iter().filter(|i| i.phase == phase) {
        let cur = sys::reg_get(&i.hive, &i.path, &i.name);
        let (st, txt) = match &cur {
            None => (St::Pending, "sin definir".to_string()),
            Some(v) if *v == i.value => (St::Applied, fmt_val(v)),
            Some(v) => (St::Pending, fmt_val(v)),
        };
        rows.push(Row {
            st,
            cur: txt,
            desc: i.desc.clone(),
            item: Item::Reg(i.clone(), cur),
        });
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
    for i in p.task.iter().filter(|i| i.phase == phase) {
        let (st, txt) = match sys::task_state(&i.path, &i.name) {
            None => (St::Missing, "no existe".to_string()),
            Some(s) if s == "Disabled" => (St::Applied, s),
            Some(s) => (St::Pending, s),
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

fn items_phase(ctx: &mut Ctx, n: u8) -> Result<()> {
    let rows = collect_rows(&ctx.profile, n);
    if rows.is_empty() {
        println!("  (sin entradas en este perfil)");
        return Ok(());
    }
    for r in &rows {
        print_row(r.st, &r.desc, &r.cur);
    }
    let pend: Vec<&Row> = rows.iter().filter(|r| r.st == St::Pending).collect();
    println!("Pendientes: {} de {}", pend.len(), rows.len());
    if ctx.audit || pend.is_empty() {
        return Ok(());
    }
    if !ctx.confirm(&format!("Aplicar {} cambios de esta fase?", pend.len())) {
        println!("Fase omitida.");
        return Ok(());
    }
    for r in pend {
        match apply_row(ctx, r) {
            Ok(_) => println!("OK: {}", r.desc),
            Err(e) => ctx.fail(&r.desc, e),
        }
    }
    Ok(())
}

// ---------- Fase 1: punto de restauracion ----------

fn phase1(ctx: &mut Ctx) -> Result<()> {
    println!("Crea un punto de restauracion del sistema.");
    if ctx.audit {
        return Ok(());
    }
    match sys::restore_point("winlite") {
        Ok(s) if s.contains("OK") => println!("Punto de restauracion creado."),
        Ok(_) => println!(
            "No se creo uno nuevo: ya existe uno de las ultimas 24 h (sirve igual como respaldo)."
        ),
        Err(e) => ctx.fail("crear el punto de restauracion", e),
    }
    Ok(())
}

// ---------- Fase 3: inicio y apps ----------

struct StartupEntry {
    hive: &'static str,
    approved: &'static str,
    name: String,
    old: Option<Vec<u8>>,
    off: bool,
}

pub fn is_startup_off(bytes: &Option<Vec<u8>>) -> bool {
    match bytes {
        Some(b) => b.first().map(|x| x % 2 == 1).unwrap_or(false),
        None => false,
    }
}

fn startup_plan(keep: &[String]) -> Vec<StartupEntry> {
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

fn phase3(ctx: &mut Ctx) -> Result<()> {
    let keep = ctx.profile.startup.keep.clone();
    let plan = startup_plan(&keep);
    println!(
        "Inicio (se conservan: {})",
        if keep.is_empty() {
            "ninguno".to_string()
        } else {
            keep.join(", ")
        }
    );
    if plan.is_empty() {
        println!("  (no hay programas de inicio en las claves Run)");
    }
    for e in &plan {
        println!(
            "  {:<30} {}",
            e.name,
            if e.off { "ya desactivado" } else { "ACTIVO" }
        );
    }
    let pend: Vec<&StartupEntry> = plan.iter().filter(|e| !e.off).collect();

    let admin = sys::is_admin();
    let mut found: Vec<(String, String)> = vec![];
    let mut errors = vec![];
    for pat in &ctx.profile.appx.remove {
        match sys::appx_find(pat, admin) {
            Ok(list) => found.extend(list),
            Err(e) => errors.push(format!("{pat}: {e}")),
        }
    }
    println!("Apps a quitar:");
    if !admin {
        println!("  (sin administrador solo se ven las del usuario actual)");
    }
    for e in &errors {
        ctx.fail("consultar apps", e);
    }
    if found.is_empty() && errors.is_empty() {
        println!("  (ninguna instalada)");
    }
    for (n, _) in &found {
        println!("  {}", n);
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
        for e in pend {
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
                    println!("OK: {}", e.name);
                }
                Err(err) => ctx.fail(&e.name, err),
            }
        }
    }
    if !found.is_empty()
        && ctx.confirm(&format!(
            "Quitar {} paquetes de Microsoft? (NO se revierte con el respaldo)",
            found.len()
        ))
    {
        for (n, full) in &found {
            match sys::appx_remove(full) {
                Ok(_) => println!("OK: {}", n),
                Err(err) => ctx.fail(n, err),
            }
        }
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

fn phase5(ctx: &mut Ctx) -> Result<()> {
    println!("Borra temporales, ejecuta DISM StartComponentCleanup (varios minutos) y hace TRIM.");
    println!("NO se revierte.");
    if ctx.audit {
        return Ok(());
    }
    if !ctx.confirm("Ejecutar la limpieza?") {
        println!("Fase omitida.");
        return Ok(());
    }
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
        println!("Temporales limpiados en {} ({} elementos)", d.display(), n);
    }
    println!("DISM StartComponentCleanup (espera, puede tardar)...");
    match sys::run(
        "dism.exe",
        &["/Online", "/Cleanup-Image", "/StartComponentCleanup"],
    ) {
        Ok((true, _)) => println!("DISM terminado."),
        Ok((false, out)) => ctx.fail("DISM", out.trim()),
        Err(e) => ctx.fail("ejecutar DISM", e),
    }
    match sys::trim_volumes() {
        Ok(s) => s.lines().for_each(|l| println!("TRIM {}", l.trim())),
        Err(e) => println!("TRIM omitido: {e}"),
    }
    Ok(())
}

// ---------- Fase 6: Defender ----------

fn phase6(ctx: &mut Ctx) -> Result<()> {
    let wanted = ctx.profile.defender.exclusions.clone();
    if wanted.is_empty() {
        println!("Sin carpetas definidas. Usa --defender-path \"D:\\Unity\" o edita [defender] en el perfil.");
        println!("Solo excluye carpetas de confianza: dejan de escanearse.");
        return Ok(());
    }
    let current: Vec<String> = sys::defender_exclusions()
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    let mut todo = vec![];
    for p in &wanted {
        if current.contains(&p.to_ascii_lowercase()) {
            println!("  [ OK ] ya excluida: {}", p);
        } else if !Path::new(p).exists() {
            println!("  [ -- ] no existe, se omite: {}", p);
        } else {
            println!("  [PEND] {}", p);
            todo.push(p.clone());
        }
    }
    if ctx.audit || todo.is_empty() {
        return Ok(());
    }
    if !ctx.confirm(&format!(
        "Excluir {} carpetas del escaneo de Defender?",
        todo.len()
    )) {
        println!("Fase omitida.");
        return Ok(());
    }
    for p in todo {
        match sys::defender_add(&p) {
            Ok(_) => {
                ctx.backups.push(Backup::Defender {
                    path: p.clone(),
                    label: format!("Exclusion de Defender: {}", p),
                });
                println!("OK: {}", p);
            }
            Err(e) => ctx.fail(&p, e),
        }
    }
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

fn phase7(ctx: &mut Ctx) -> Result<()> {
    let gb = ctx.profile.wsl.memory_gb;
    if gb == 0 {
        println!("Sin limite definido. Usa --wsl-memory-gb 6 (base: la mitad de tu RAM) o edita [wsl] en el perfil.");
        return Ok(());
    }
    let profile_dir =
        std::env::var("USERPROFILE").map_err(|_| anyhow!("no se encontro USERPROFILE"))?;
    let file = PathBuf::from(profile_dir).join(".wslconfig");
    println!("Se escribira memory={}GB en {}", gb, file.display());
    if ctx.audit {
        return Ok(());
    }
    if !ctx.confirm("Aplicar?") {
        println!("Fase omitida.");
        return Ok(());
    }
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
    println!("Listo. Ejecuta 'wsl --shutdown' y reinicia Docker Desktop para que aplique.");
    Ok(())
}

// ---------- Ejecucion de fases ----------

pub fn run_phase(ctx: &mut Ctx, n: u8) -> Result<()> {
    let name = PHASES
        .iter()
        .find(|p| p.0 == n)
        .map(|p| p.1)
        .ok_or_else(|| anyhow!("fase invalida: {n} (usa 1 a 7)"))?;
    println!("\n===== FASE {}: {} =====", n, name);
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
        Backup::File { .. } => false,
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
        };
        match res {
            Ok(_) => println!("Revertido: {}", b.label()),
            Err(e) => {
                failed += 1;
                println!("FALLO al revertir {}: {}", b.label(), e);
            }
        }
    }
    if failed > 0 {
        return Err(anyhow!("{failed} cambios no se pudieron revertir"));
    }
    println!("Listo. Reinicia para que todo vuelva a su estado.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
