//! Plan de energia "Maximo rendimiento" (Ultimate Performance), oculto en Windows.
use crate::sys;
use anyhow::{anyhow, Result};

/// Plantilla oculta que trae Windows.
const ULTIMATE: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";
/// Copia que crea winlite; con un GUID fijo, repetir no acumula planes.
pub const OURS: &str = "77696e6c-6974-4500-8000-000000000001";

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub guid: String,
    pub name: String,
    pub active: bool,
}

#[derive(Clone, Debug)]
pub struct State {
    pub active: Plan,
    pub plans: Vec<Plan>,
    pub battery: bool,
}

impl State {
    pub fn is_ultimate(&self) -> bool {
        is_ultimate(&self.active)
    }
}

fn is_ultimate(p: &Plan) -> bool {
    let name = p.name.trim().to_lowercase();
    p.guid.eq_ignore_ascii_case(ULTIMATE)
        || p.guid.eq_ignore_ascii_case(OURS)
        || name == "ultimate performance"
        || name == "máximo rendimiento"
}

/// Salida de `powercfg /list`: `...: <guid>  (<nombre>) *` (el asterisco marca el activo).
fn parse(text: &str, battery: bool) -> Option<State> {
    let plans: Vec<Plan> = text
        .lines()
        .filter_map(|l| {
            let l = l.trim();
            let start = l.find(": ")? + 2;
            let guid = l.get(start..start + 36)?;
            if guid.split('-').map(str::len).ne([8, 4, 4, 4, 12]) {
                return None;
            }
            let rest = &l[start + 36..];
            let name = rest.get(rest.find('(')? + 1..rest.rfind(')')?)?;
            Some(Plan {
                guid: guid.to_ascii_lowercase(),
                name: name.to_string(),
                active: rest.ends_with('*'),
            })
        })
        .collect();
    let active = plans.iter().find(|p| p.active)?.clone();
    Some(State {
        active,
        plans,
        battery,
    })
}

/// true si el equipo tiene bateria.
fn has_battery() -> bool {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct Status {
            ac: u8,
            flag: u8,
            percent: u8,
            saver: u8,
            life: u32,
            full: u32,
        }
        extern "system" {
            fn GetSystemPowerStatus(s: *mut Status) -> i32;
        }
        let mut s = Status {
            ac: 0,
            flag: 255,
            percent: 0,
            saver: 0,
            life: 0,
            full: 0,
        };
        // SAFETY: estructura con la disposicion de SYSTEM_POWER_STATUS.
        if unsafe { GetSystemPowerStatus(&mut s) } != 0 {
            // 128 = sin bateria, 255 = desconocido.
            return s.flag != 255 && s.flag & 128 == 0;
        }
    }
    false
}

pub fn query() -> Result<State> {
    // `powercfg` escribe en la pagina de codigos OEM: se decodifica asi para no romper los acentos.
    let out = sys::ps(
        "[Console]::OutputEncoding=[Text.Encoding]::GetEncoding([Globalization.CultureInfo]::CurrentCulture.TextInfo.OEMCodePage); \
         $l = & \"$env:SystemRoot\\System32\\powercfg.exe\" /list; \
         [Console]::OutputEncoding=[Text.Encoding]::UTF8; $l",
    )?;
    parse(&out, has_battery()).ok_or_else(|| anyhow!("no se pudo leer el plan de energía"))
}
fn powercfg(args: &[&str]) -> Result<()> {
    let (ok, out) = sys::run("powercfg.exe", args)?;
    if !ok {
        return Err(anyhow!("powercfg {} falló {}", args.join(" "), out.trim()));
    }
    Ok(())
}

/// Activa "Maximo rendimiento". Devuelve (plan anterior, si se creo una copia nueva).
pub fn enable() -> Result<(String, bool)> {
    let before = query()?;
    let previous = before.active.guid.clone();
    let existing = before.plans.iter().find(|p| is_ultimate(p));
    let (target, created) = match existing {
        Some(p) => (p.guid.clone(), false),
        None => {
            powercfg(&["/duplicatescheme", ULTIMATE, OURS])?;
            (OURS.to_string(), true)
        }
    };
    let switched = powercfg(&["/setactive", &target])
        .and_then(|_| query())
        .is_ok_and(|s| s.is_ultimate());
    if !switched {
        if created {
            let _ = powercfg(&["/delete", OURS]);
        }
        return Err(anyhow!(
            "Windows no dejó activar el plan (es habitual en portátiles con Modern Standby)"
        ));
    }
    Ok((previous, created))
}

pub fn restore(previous: &str, created: bool) -> Result<()> {
    powercfg(&["/setactive", previous])?;
    if created {
        powercfg(&["/delete", OURS])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plans_and_recognises_ultimate_copies() {
        let s = parse(
            "Combinaciones de energía existentes (* activas)\r\n\
             -----------------------------------\r\n\
             GUID de plan de energía: 381B4222-f694-41f0-9685-ff5bb260df2e  (Equilibrado) *\r\n\
             GUID de plan de energía: dd9b272d-6770-4e08-bdea-5fcacf2bd29d  (Máximo rendimiento)\r\n\
             GUID de plan de energía: e5c0ec00-0000-4000-8000-00000000e002  (PowerSwitch Máximo rendimiento)\r\n",
            true,
        )
        .unwrap();
        assert_eq!(s.active.guid, "381b4222-f694-41f0-9685-ff5bb260df2e");
        assert_eq!(s.active.name, "Equilibrado");
        assert!(s.battery && !s.is_ultimate());
        let ultimate: Vec<_> = s.plans.iter().filter(|p| is_ultimate(p)).collect();
        assert_eq!(ultimate.len(), 1);
        assert!(parse("sin planes", false).is_none());
    }
    /// Solo lectura: la consulta real funciona (los runners sin planes devuelven error claro).
    #[cfg(windows)]
    #[test]
    fn real_query_does_not_panic() {
        if let Ok(s) = query() {
            assert_eq!(s.active.guid.len(), 36);
        }
    }
}
