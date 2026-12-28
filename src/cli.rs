use crate::{browser, engine, profile, say, sys};
use anyhow::{anyhow, Result};
use clap::{Parser, Subcommand};
use std::io::{self, Write};

#[derive(Parser)]
#[command(
    name = "winlite-cli",
    version,
    about = "Auditoria y debloat reversible de Windows (perfiles TOML)"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,

    /// Perfil: "default", "nitro5" o la ruta a un archivo .toml
    #[arg(long, global = true)]
    profile: Option<String>,

    /// (interno) carpeta de trabajo al relanzar como administrador
    #[arg(long, global = true, hide = true)]
    cwd: Option<String>,

    /// (interno) espera Enter al terminar
    #[arg(long, global = true, hide = true)]
    pause: bool,
}

#[derive(Subcommand)]
enum Cmd {
    /// Muestra el estado actual sin cambiar nada
    Audit {
        /// Fases a revisar, separadas por comas (por defecto todas)
        #[arg(short, long, value_delimiter = ',')]
        phase: Vec<u8>,
    },
    /// Aplica cambios (pide confirmacion en cada fase)
    Apply {
        /// Fases a aplicar, separadas por comas (ej. 1,2,3,4)
        #[arg(short, long, value_delimiter = ',')]
        phase: Vec<u8>,
        /// Todas las fases (1 a 7)
        #[arg(long)]
        all: bool,
        /// No pedir confirmacion
        #[arg(short, long)]
        yes: bool,
        /// Carpeta a excluir de Defender (fase 6); se puede repetir
        #[arg(long)]
        defender_path: Vec<String>,
        /// Limite de RAM para WSL2 en GB (fase 7)
        #[arg(long)]
        wsl_memory_gb: Option<u32>,
    },
    /// Revierte los cambios de un archivo de respaldo
    Revert { file: String },
    /// Detecta navegadores Chromium y los optimiza (sin --apply solo muestra el estado)
    Browsers {
        /// Aplicar los ajustes recomendados
        #[arg(long)]
        apply: bool,
        /// Incluir tambien los opcionales (tienen contrapartidas)
        #[arg(long)]
        all: bool,
        /// Solo estos: chrome, edge, brave, vivaldi, chromium, opera, operagx
        #[arg(long, value_delimiter = ',')]
        only: Vec<String>,
        /// Cerrar los navegadores abiertos para poder cambiar sus flags
        #[arg(long)]
        close: bool,
        /// No pedir confirmacion
        #[arg(short, long)]
        yes: bool,
    },
    /// Plan de energia "Maximo rendimiento" (sin --apply solo muestra el estado)
    Power {
        #[arg(long)]
        apply: bool,
        /// No pedir confirmacion
        #[arg(short, long)]
        yes: bool,
    },
    /// Lista las fases
    Phases,
    /// Asistente en consola (lo que hace el doble clic en winlite-cli.exe)
    Interactive,
}

fn pause() {
    print!("\nPresiona Enter para salir...");
    let _ = io::stdout().flush();
    let mut s = String::new();
    let _ = io::stdin().read_line(&mut s);
}

/// Si no somos administrador, relanza elevado con los mismos argumentos. Devuelve true si se relanzo.
fn relaunch_if_needed(extra_args: Option<Vec<String>>) -> Result<bool> {
    if sys::is_admin() {
        return Ok(false);
    }
    let mut args: Vec<String> = match extra_args {
        Some(a) => a,
        None => std::env::args().skip(1).collect(),
    };
    if !args.iter().any(|a| a == "--pause") {
        args.push("--pause".to_string());
    }
    // El proceso elevado arranca en System32: sin esto fallan las rutas relativas.
    if let Ok(dir) = std::env::current_dir() {
        args.push("--cwd".to_string());
        args.push(dir.to_string_lossy().to_string());
    }
    println!("Se necesitan permisos de administrador. Acepta el aviso de Windows (UAC)...");
    sys::relaunch_elevated(&args)?;
    Ok(true)
}

fn parse_phases(list: Vec<u8>, all: bool, default_all: bool) -> Result<Vec<u8>> {
    let mut v: Vec<u8> = if all || (list.is_empty() && default_all) {
        (1..=7).collect()
    } else {
        list
    };
    if v.is_empty() {
        return Err(anyhow!("indica las fases con --phase 1,2,3 o usa --all"));
    }
    if let Some(n) = v.iter().find(|n| !(1..=7).contains(*n)) {
        return Err(anyhow!("fase invalida: {n} (usa 1 a 7)"));
    }
    v.sort_unstable();
    v.dedup();
    Ok(v)
}

fn finish(ctx: &engine::Ctx) -> Result<()> {
    if ctx.failures > 0 {
        return Err(anyhow!(
            "terminado con {} fallos (revisa las lineas FALLO)",
            ctx.failures
        ));
    }
    println!("\nTerminado. Reinicia para que todos los cambios surtan efecto.");
    Ok(())
}

fn interactive(profile: profile::Profile, profile_arg: &Option<String>) -> Result<()> {
    println!(
        "winlite {} - perfil: {} - {}",
        env!("CARGO_PKG_VERSION"),
        profile.name,
        profile.description
    );
    println!("Revisando el estado actual (no se cambia nada todavia)...");
    let mut ctx = engine::Ctx::new(profile, true, false);
    for n in [2u8, 3, 4] {
        engine::run_phase(&mut ctx, n)?;
    }
    println!("\nSe aplicaran las fases 1 a 4 (punto de restauracion, telemetria/privacidad,");
    println!("inicio y apps de Microsoft, interfaz). Son reversibles salvo quitar las apps.");
    print!("Aplicar ahora? [s/N]: ");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    if !engine::is_yes(&line) {
        println!("No se aplico nada.");
    } else {
        let mut args = vec![
            "apply".to_string(),
            "--phase".to_string(),
            "1,2,3,4".to_string(),
            "--yes".to_string(),
        ];
        if let Some(p) = profile_arg {
            args.push("--profile".to_string());
            args.push(p.clone());
        }
        if relaunch_if_needed(Some(args))? {
            return Ok(());
        }
        let mut ctx = engine::Ctx::new(ctx.profile.clone(), false, true);
        for n in [1u8, 2, 3, 4] {
            engine::run_phase(&mut ctx, n)?;
        }
        finish(&ctx)?;
    }
    println!("\nFases avanzadas: winlite-cli apply --phase 5 | 6 --defender-path \"D:\\Unity\" | 7 --wsl-memory-gb 6");
    Ok(())
}

fn browsers_cmd(
    prof: profile::Profile,
    apply: bool,
    all: bool,
    only: &[String],
    close: bool,
    yes: bool,
) -> Result<()> {
    if let Some(bad) = only.iter().find(|i| browser::kind(i).is_none()) {
        return Err(anyhow!("navegador desconocido: {bad}"));
    }
    let found: Vec<_> = engine::scan_browsers()
        .into_iter()
        .filter(|b| only.is_empty() || only.iter().any(|i| i == b.info.id))
        .collect();
    if found.is_empty() {
        say!("No se encontraron navegadores basados en Chromium.");
        return Ok(());
    }
    let mut plans = vec![];
    for b in &found {
        say!(
            "\n{} {}{}",
            b.info.name,
            b.info.version.as_deref().unwrap_or(""),
            if b.running { " (abierto)" } else { "" }
        );
        for r in &b.rows {
            let tag = if r.st == engine::St::Applied {
                "[ OK ]"
            } else {
                "[PEND]"
            };
            say!("  {tag} {}  ({})", r.desc, r.cur);
        }
        for (f, active) in browser::FLAGS.iter().zip(&b.flags) {
            let tag = if *active { "[ OK ]" } else { "[PEND]" };
            say!("  {tag} flag {}: {}", f.id, f.desc);
        }
        let (rows, flags) = if all {
            (vec![true; b.rows.len()], vec![true; browser::FLAGS.len()])
        } else {
            engine::recommended_browser(b)
        };
        plans.extend(engine::BrowserPlan::select(b, &rows, &flags, close));
    }
    if !apply {
        say!("\nPara aplicar lo recomendado: winlite-cli browsers --apply");
        return Ok(());
    }
    if plans.is_empty() {
        say!("\nNada que aplicar.");
        return Ok(());
    }
    let n: usize = plans.iter().map(|p| p.steps()).sum();
    let mut ctx = engine::Ctx::new(prof, false, yes);
    if !ctx.confirm(&format!("\nAplicar {n} ajustes a los navegadores?")) {
        say!("No se aplico nada.");
        return Ok(());
    }
    // Ya confirmado: el proceso elevado no vuelve a preguntar.
    if plans.iter().any(|p| !p.rows.is_empty()) {
        let mut args: Vec<String> = std::env::args().skip(1).collect();
        args.push("--yes".into());
        if relaunch_if_needed(Some(args))? {
            return Ok(());
        }
    }
    engine::apply_browsers(&mut ctx, &plans);
    ctx.save_backup("fase8");
    finish(&ctx)
}

fn power_cmd(prof: profile::Profile, apply: bool, yes: bool) -> Result<()> {
    let state = crate::power::query()?;
    say!("Plan activo: {}", state.active.name);
    if state.is_ultimate() {
        say!("Maximo rendimiento ya esta activo.");
        return Ok(());
    }
    if state.battery {
        say!("Aviso: este equipo tiene bateria; con este plan durara menos.");
    }
    if !apply {
        say!("Para activarlo: winlite-cli power --apply");
        return Ok(());
    }
    let mut ctx = engine::Ctx::new(prof, false, yes);
    if !ctx.confirm("Activar Maximo rendimiento?") {
        say!("No se aplico nada.");
        return Ok(());
    }
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    args.push("--yes".into());
    if relaunch_if_needed(Some(args))? {
        return Ok(());
    }
    engine::apply_power(&mut ctx);
    ctx.save_backup("fase9");
    finish(&ctx)
}

fn run(cli: Cli) -> Result<()> {
    if let Some(dir) = &cli.cwd {
        std::env::set_current_dir(dir)?;
    }
    let mut prof = profile::load(cli.profile.as_deref())?;

    match cli.cmd {
        None | Some(Cmd::Interactive) => interactive(prof, &cli.profile),
        Some(Cmd::Browsers {
            apply,
            all,
            only,
            close,
            yes,
        }) => browsers_cmd(prof, apply, all, &only, close, yes),
        Some(Cmd::Power { apply, yes }) => power_cmd(prof, apply, yes),
        Some(Cmd::Phases) => {
            for (n, name) in profile::PHASES {
                println!("  {}  {}", n, name);
            }
            Ok(())
        }
        Some(Cmd::Audit { phase }) => {
            let phases = parse_phases(phase, false, true)?;
            if !sys::is_admin() {
                println!("Aviso: sin administrador, apps, tareas y exclusiones pueden verse incompletas.");
            }
            let mut ctx = engine::Ctx::new(prof, true, false);
            phases
                .iter()
                .try_for_each(|n| engine::run_phase(&mut ctx, *n))
        }
        Some(Cmd::Apply {
            phase,
            all,
            yes,
            defender_path,
            wsl_memory_gb,
        }) => {
            let phases = parse_phases(phase, all, false)?;
            if engine::apply_needs_admin(&prof, &phases) && relaunch_if_needed(None)? {
                return Ok(());
            }
            prof.defender.exclusions.extend(defender_path);
            if let Some(g) = wsl_memory_gb {
                prof.wsl.memory_gb = g;
            }
            let mut ctx = engine::Ctx::new(prof, false, yes);
            phases
                .iter()
                .try_for_each(|n| engine::run_phase(&mut ctx, *n))?;
            finish(&ctx)
        }
        Some(Cmd::Revert { file }) => {
            // Comprobar el archivo antes de pedir permisos.
            let entries = engine::read_backup(&file)?;
            if engine::backup_needs_admin(&entries) && relaunch_if_needed(None)? {
                return Ok(());
            }
            engine::revert(&file)
        }
    }
}

pub fn main_cli() {
    let cli = Cli::parse();
    // Doble clic (sin subcomando) o proceso elevado: la ventana no debe cerrarse sola.
    let wait = cli.pause || matches!(cli.cmd, None | Some(Cmd::Interactive));
    let result = run(cli);
    if let Err(e) = &result {
        eprintln!("\nERROR: {e:#}");
    }
    if wait {
        pause();
    }
    if result.is_err() {
        std::process::exit(1);
    }
}
