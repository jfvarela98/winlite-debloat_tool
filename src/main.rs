mod engine;
mod profile;
mod sys;

use anyhow::{anyhow, Result};
use clap::{Parser, Subcommand};
use std::io::{self, Write};

#[derive(Parser)]
#[command(
    name = "winlite",
    version,
    about = "Auditoria y debloat reversible de Windows (perfiles TOML)"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,

    /// Perfil: "default", "nitro5" o la ruta a un archivo .toml
    #[arg(long, global = true)]
    profile: Option<String>,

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
    /// Lista las fases
    Phases,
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
    v.sort_unstable();
    v.dedup();
    Ok(v)
}

fn interactive(profile: profile::Profile, profile_arg: &Option<String>) -> Result<()> {
    println!("winlite {} - perfil: {} - {}", env!("CARGO_PKG_VERSION"), profile.name, profile.description);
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
        println!("\nTerminado. Reinicia para que todos los cambios surtan efecto.");
    }
    println!("\nFases avanzadas: winlite apply --phase 5 | 6 --defender-path \"D:\\Unity\" | 7 --wsl-memory-gb 6");
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let mut prof = profile::load(cli.profile.as_deref())?;
    let pause_at_end = cli.pause;

    let result: Result<()> = match cli.cmd {
        None => {
            let r = interactive(prof, &cli.profile);
            pause();
            return r;
        }
        Some(Cmd::Phases) => {
            for (n, name) in profile::PHASES {
                println!("  {}  {}", n, name);
            }
            Ok(())
        }
        Some(Cmd::Audit { phase }) => {
            let phases = parse_phases(phase, false, true)?;
            let mut ctx = engine::Ctx::new(prof, true, false);
            phases.iter().try_for_each(|n| engine::run_phase(&mut ctx, *n))
        }
        Some(Cmd::Apply {
            phase,
            all,
            yes,
            defender_path,
            wsl_memory_gb,
        }) => {
            let phases = parse_phases(phase, all, false)?;
            if relaunch_if_needed(None)? {
                return Ok(());
            }
            prof.defender.exclusions.extend(defender_path);
            if let Some(g) = wsl_memory_gb {
                prof.wsl.memory_gb = g;
            }
            let mut ctx = engine::Ctx::new(prof, false, yes);
            let r = phases.iter().try_for_each(|n| engine::run_phase(&mut ctx, *n));
            if r.is_ok() {
                println!("\nTerminado. Reinicia para que todos los cambios surtan efecto.");
            }
            r
        }
        Some(Cmd::Revert { file }) => {
            if relaunch_if_needed(None)? {
                return Ok(());
            }
            engine::revert(&file)
        }
    };
    if pause_at_end {
        pause();
    }
    result
}
