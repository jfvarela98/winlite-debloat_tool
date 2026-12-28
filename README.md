# winlite

Programa en Rust (un `.exe` con interfaz gráfica y otro de consola, sin instalación) para **auditar** y **limpiar Windows 11** de forma reversible, por fases y con perfiles en TOML.
Pensado para dejar rápido un Windows recién instalado como el de mi Acer Nitro 5 (LTSC) y repetirlo en el PC nuevo.

> Aviso: modifica el registro, servicios y tareas del sistema. Crea un punto de restauración (fase 1) y guarda un respaldo `.json` de cada fase para poder revertir. Quitar apps de Microsoft (fase 3), la limpieza de disco (fase 5) **no se revierten**. Probado solo en Windows 11 IoT Enterprise LTSC 25H2; en otras ediciones audita primero.

## En un PC nuevo (pocos clics)

1. Instala Windows y actualiza.
2. Descarga `winlite.exe` desde la página de **Releases** de este repositorio. Es portable: no se instala ni necesita nada más (Windows 10/11 de 64 bits). `winlite-portable-x64.zip` añade la versión de consola, este README y los perfiles.
   No está firmado: si aparece SmartScreen, pulsa *Más información* → *Ejecutar de todas formas* (ver [cómo firmarlo](docs/FIRMA.md)).
3. Doble clic en `winlite.exe`:
   - **Resumen** muestra cuánto de cada área ya está aplicado.
   - En cada sección (Privacidad, Inicio y apps, Interfaz, Navegadores, Limpieza, Defender, WSL) marca con las casillas lo que quieres. Cada ajuste dice qué valor tiene ahora y cuál quedará.
   - Pulsa **Reiniciar como administrador** (aviso de Windows) y luego **Aplicar cambios**. Verás el progreso y el registro en vivo.
   - **Respaldos** permite revertir cualquier fase con un botón.
4. Reinicia.

La selección *Recomendada* marca todo lo reversible que falta. Lo que no se puede deshacer (quitar apps de Microsoft, limpieza de disco) empieza desmarcado y pide confirmación aparte.

Para compilarlo tú mismo: instala Rust (`winget install Rustlang.Rustup`) y ejecuta `cargo build --release`; los programas quedan en `target\release\`.

## Fases

| Fase | Qué hace | ¿Reversible? |
|---|---|---|
| 1 | Punto de restauración | — |
| 2 | Telemetría, privacidad, servicios y tareas programadas | Sí |
| 3 | Desactiva programas de inicio y quita apps de Microsoft | Inicio sí, apps no |
| 4 | Interfaz y rendimiento visual (animaciones, Game Bar, Modo Juego, Inicio rápido off…) | Sí |
| 5 | Limpieza: temporales, `DISM StartComponentCleanup`, TRIM | No |
| 6 | Exclusiones de Defender (carpetas de Unity, Steam…) | Sí |
| 7 | Límite de RAM para WSL2/Docker (`.wslconfig`) | Sí |

## Navegadores

La pestaña **Navegadores** detecta Chrome, Edge, Brave, Vivaldi, Chromium, Opera y Opera GX. El botón **Optimizar navegadores** aplica lo recomendado de una vez:

- **Directivas** (registro, `HKLM\SOFTWARE\Policies\...`): no seguir en segundo plano, descargar y congelar pestañas inactivas, sin IA integrada ni modelo local de varios GB, sin telemetría ni promociones.
- **Flags** (`Local State`): descargas en paralelo. El navegador debe estar cerrado; winlite puede cerrarlo si lo autorizas.

Opcionales, sin marcar porque tienen contrapartida: ahorro de memoria al máximo, sin precarga de páginas, corrector y sugerencias en la nube desactivados, sin Google Cast y flags de GPU (rasterizado, zero-copy, ignorar la lista de GPU vetadas).

Notas:

- Muchos flags que circulan por foros ya vienen activados (QUIC, scroll suave, Skia Graphite, rasterizado por GPU) o no se deben tocar en Windows (DrDC). Solo se incluyen los comprobados en el código de Chromium 159.
- `StartupBoostEnabled` es una directiva de Edge; en Chrome no hace nada.
- El navegador mostrará que lo administra tu organización. Para quitarlo, revierte en **Respaldos**.
- Las directivas de Chrome y Edge están verificadas; las de Brave y Vivaldi son menos estables. Comprueba en `chrome://policy` (`brave://policy`, `vivaldi://policy`). Opera no admite directivas.

## Plan de energía «Máximo rendimiento»

En **Interfaz y rendimiento** (o `winlite-cli power --apply`) se activa el plan oculto de Windows. Gasta más batería, por eso no entra en la selección recomendada. En portátiles con Modern Standby Windows puede rechazarlo; winlite lo avisa y no cambia nada. Se revierte al plan anterior desde **Respaldos**.

## Consola (`winlite-cli.exe`)

```powershell
winlite-cli                                  # modo interactivo (doble clic)
winlite-cli phases                           # lista las fases
winlite-cli audit                            # estado de todas las fases, sin cambiar nada
winlite-cli audit --phase 2,4
winlite-cli apply --phase 1,2,3,4            # pide confirmación en cada fase
winlite-cli apply --phase 1,2,3,4 --yes      # sin confirmaciones
winlite-cli apply --phase 6 --defender-path "D:\Unity" --defender-path "D:\SteamLibrary"
winlite-cli apply --phase 7 --wsl-memory-gb 6
winlite-cli browsers                         # detecta navegadores y muestra su estado
winlite-cli browsers --apply --close         # lo recomendado, cerrando los que estén abiertos
winlite-cli browsers --apply --all --only chrome,edge
winlite-cli power --apply                    # plan «Máximo rendimiento»
winlite-cli revert .\backups\backup_fase2_XXXXXXXXXX.json
```

Los respaldos se guardan en una carpeta `backups` junto al `.exe` (si no se puede escribir ahí, en `%LOCALAPPDATA%\winlite\backups`).

Al pedir permisos de administrador, usa **tu propia cuenta**: si escribes las credenciales de otra, los ajustes por usuario se aplican a esa cuenta. Sin administrador, `audit` puede no ver todas las apps, tareas o exclusiones. Tras la fase 7 ejecuta `wsl --shutdown`.

## Perfiles

Un perfil es un `.toml` con lo que se revisa y se cambia. Incluidos:

- `default`: perfil general (por defecto).
- `nitro5`: el de mi Acer Nitro 5; además conserva en el inicio `Twinkle Tray` y `OemDrv`.

```powershell
winlite-cli --profile nitro5 audit
winlite-cli --profile .\profiles\mi-pc.toml apply --phase 2
```

Para crear el de otro PC copia `profiles/default.toml`, cambia `name`, la lista `[startup] keep`, `[defender] exclusions`, `[wsl] memory_gb` y añade o quita bloques `[[reg]]`, `[[service]]` y `[[task]]` (solo en las fases 2 y 4). Tras editar un perfil incluido hay que recompilar; los perfiles pasados por ruta se leen al ejecutar.

## Qué no toca

Windows Update, Defender (salvo las exclusiones que tú definas), el servicio de búsqueda ni `SysMain`. El plan de energía solo cambia si marcas «Máximo rendimiento»; con batería conviene dejarlo en Equilibrado.

## Scripts de PowerShell

`scripts/Optimize-Windows.ps1` es la versión original en PowerShell de las mismas fases, útil si no quieres usar el `.exe`.

## Desarrollo

```powershell
cargo test
cargo build --release
```

`cargo test` incluye pruebas que aplican y revierten valores en claves desechables de `HKCU`. `scripts/ci-e2e.ps1` aplica y revierte las fases 2, 3, 4, 6 y 7 con administrador y solo se ejecuta en GitHub Actions. La lógica de fases, perfiles y respaldos se prueba en cualquier sistema. El acceso al registro, servicios y tareas solo funciona en Windows; el workflow de GitHub Actions compila y prueba en `windows-latest` y publica el `.exe` al crear una etiqueta `v*`.
