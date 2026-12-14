<#
Optimize-Windows.ps1  -  Windows PowerShell 5.1, ejecutar como Administrador

  .\Optimize-Windows.ps1                       -> muestra las fases
  .\Optimize-Windows.ps1 -Phase 2 -Audit       -> solo muestra el estado de la fase 2 (no cambia nada)
  .\Optimize-Windows.ps1 -Phase 1,2,3          -> aplica esas fases (pide SI en cada una)
  .\Optimize-Windows.ps1 -All                  -> todas las fases
  .\Optimize-Windows.ps1 -Revert .\backup_fase2_XXXX.json

Opciones:
  -KeepStartup 'Twinkle Tray','OemDrv'         programas de inicio que se conservan (fase 3)
  -DefenderPaths 'D:\Unity','D:\SteamLibrary'  carpetas a excluir de Defender (fase 6)
  -WslMemoryGB 6                               limite de RAM para WSL2/Docker (fase 7)

Fases:
  1 Punto de restauracion
  2 Telemetria, privacidad, servicios y tareas
  3 Programas de inicio y apps de Microsoft
  4 Interfaz y rendimiento visual
  5 Limpieza de disco
  6 Exclusiones de Defender
  7 Limite de RAM para WSL2/Docker
#>
[CmdletBinding()]
param(
    [int[]]$Phase,
    [switch]$All,
    [switch]$Audit,
    [string[]]$KeepStartup = @('Twinkle Tray','OemDrv'),
    [string[]]$DefenderPaths = @(),
    [int]$WslMemoryGB = 0,
    [string]$Revert
)

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
$ts = Get-Date -Format 'yyyyMMdd_HHmmss'
$here = $PSScriptRoot
if ([string]::IsNullOrEmpty($here)) { $here = (Get-Location).Path }

$phases = @(
    [pscustomobject]@{ N = 1; Name = 'Punto de restauracion' }
    [pscustomobject]@{ N = 2; Name = 'Telemetria, privacidad, servicios y tareas' }
    [pscustomobject]@{ N = 3; Name = 'Programas de inicio y apps de Microsoft' }
    [pscustomobject]@{ N = 4; Name = 'Interfaz y rendimiento visual' }
    [pscustomobject]@{ N = 5; Name = 'Limpieza de disco (temporales, componentes, TRIM)' }
    [pscustomobject]@{ N = 6; Name = 'Exclusiones de Defender (requiere -DefenderPaths)' }
    [pscustomobject]@{ N = 7; Name = 'Limite de RAM para WSL2/Docker (requiere -WslMemoryGB)' }
)

# ---------- Respaldo ----------
$script:Backup = New-Object System.Collections.ArrayList
function Add-Backup($obj) { [void]$script:Backup.Add($obj) }
function Save-Backup($tag) {
    if ($script:Backup.Count -gt 0) {
        $f = Join-Path $here ("backup_{0}_{1}.json" -f $tag, $ts)
        ConvertTo-Json -InputObject @($script:Backup) | Set-Content -Path $f -Encoding UTF8
        Write-Host "Respaldo: $f" -ForegroundColor Cyan
        Write-Host "Revertir: .\Optimize-Windows.ps1 -Revert `"$f`"" -ForegroundColor Cyan
        $script:Backup.Clear()
    }
}
function Confirm-Si($msg) { return ((Read-Host "$msg Escribe SI") -eq 'SI') }

# ---------- Definicion de items (fases 2 y 4) ----------
function NewReg($ph,$d,$p,$n,$v,$k) {
    if (-not $k) { $k = 'DWord' }
    [pscustomobject]@{ Type='Reg'; Phase=$ph; Desc=$d; Path=$p; Name=$n; Value=$v; Kind=$k }
}
function NewSvc($ph,$d,$n)    { [pscustomobject]@{ Type='Svc';  Phase=$ph; Desc=$d; Name=$n } }
function NewTask($ph,$d,$p,$n) { [pscustomobject]@{ Type='Task'; Phase=$ph; Desc=$d; Path=$p; Name=$n } }

$items = @(
    # Fase 2: telemetria y privacidad
    (NewReg 2 'Telemetria al nivel minimo (0)' 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\DataCollection' 'AllowTelemetry' 0)
    (NewReg 2 'Desactivar Windows Error Reporting' 'HKLM:\SOFTWARE\Microsoft\Windows\Windows Error Reporting' 'Disabled' 1)
    (NewReg 2 'Sin experiencias personalizadas con datos de diagnostico' 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\CloudContent' 'DisableTailoredExperiencesWithDiagnosticData' 1)
    (NewReg 2 'ID de publicidad desactivado' 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\AdvertisingInfo' 'DisabledByGroupPolicy' 1)
    (NewReg 2 'Historial de actividad: feed' 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\System' 'EnableActivityFeed' 0)
    (NewReg 2 'Historial de actividad: publicar' 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\System' 'PublishUserActivities' 0)
    (NewReg 2 'Historial de actividad: subir' 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\System' 'UploadUserActivities' 0)
    (NewReg 2 'Sin contenido/apps sugeridas (consumer features)' 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\CloudContent' 'DisableWindowsConsumerFeatures' 1)
    (NewReg 2 'Optimizacion de entrega: solo HTTP (sin P2P)' 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization' 'DODownloadMode' 0)
    (NewSvc 2 'Telemetria (Connected User Experiences)' 'DiagTrack')
    (NewSvc 2 'WAP Push (telemetria)' 'dmwappushservice')
    (NewSvc 2 'Windows Error Reporting' 'WerSvc')
    (NewSvc 2 'Mapas descargados' 'MapsBroker')
    (NewSvc 2 'Geolocalizacion' 'lfsvc')
    (NewSvc 2 'Modo demo de tienda' 'RetailDemo')
    (NewSvc 2 'Registro remoto' 'RemoteRegistry')
    (NewSvc 2 'Fax' 'Fax')
    (NewTask 2 'Compatibility Appraiser' '\Microsoft\Windows\Application Experience\' 'Microsoft Compatibility Appraiser')
    (NewTask 2 'ProgramDataUpdater' '\Microsoft\Windows\Application Experience\' 'ProgramDataUpdater')
    (NewTask 2 'CEIP Consolidator' '\Microsoft\Windows\Customer Experience Improvement Program\' 'Consolidator')
    (NewTask 2 'CEIP UsbCeip' '\Microsoft\Windows\Customer Experience Improvement Program\' 'UsbCeip')
    (NewTask 2 'Disk Diagnostic Data Collector' '\Microsoft\Windows\DiskDiagnostic\' 'Microsoft-Windows-DiskDiagnosticDataCollector')

    # Fase 4: interfaz y rendimiento visual
    (NewReg 4 'Sin sugerencias web (Bing) en busqueda de Inicio' 'HKCU:\Software\Policies\Microsoft\Windows\Explorer' 'DisableSearchBoxSuggestions' 1)
    (NewReg 4 'Widgets / noticias desactivados' 'HKLM:\SOFTWARE\Policies\Microsoft\Dsh' 'AllowNewsAndInterests' 0)
    (NewReg 4 'Sin transparencias' 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Themes\Personalize' 'EnableTransparency' 0)
    (NewReg 4 'Sin animaciones en la barra de tareas' 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\Advanced' 'TaskbarAnimations' 0)
    (NewReg 4 'Sin animacion al minimizar/maximizar' 'HKCU:\Control Panel\Desktop\WindowMetrics' 'MinAnimate' '0' 'String')
    (NewReg 4 'Xbox Game Bar: captura en segundo plano desactivada' 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\GameDVR' 'AppCaptureEnabled' 0)
    (NewReg 4 'Xbox Game Bar: GameDVR desactivado' 'HKCU:\System\GameConfigStore' 'GameDVR_Enabled' 0)
    (NewReg 4 'Modo Juego activado' 'HKCU:\Software\Microsoft\GameBar' 'AutoGameModeEnabled' 1)
    (NewReg 4 'Sin apps sugeridas (panel de Inicio)' 'HKCU:\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager' 'SystemPaneSuggestionsEnabled' 0)
    (NewReg 4 'Sin instalacion silenciosa de apps sugeridas' 'HKCU:\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager' 'SilentInstalledAppsEnabled' 0)
    (NewReg 4 'Sin apps preinstaladas promocionadas' 'HKCU:\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager' 'PreInstalledAppsEnabled' 0)
    (NewReg 4 'Sin consejos y sugerencias de Windows' 'HKCU:\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager' 'SubscribedContent-338389Enabled' 0)
    (NewReg 4 'Inicio rapido desactivado (apagado completo real)' 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\Power' 'HiberbootEnabled' 0)
)

# ---------- Estado y aplicacion ----------
function Get-State($i) {
    switch ($i.Type) {
        'Reg' {
            $cur = (Get-ItemProperty -Path $i.Path -Name $i.Name -ErrorAction SilentlyContinue).($i.Name)
            if ($null -eq $cur) { return @{ Status='Pendiente'; Cur='(sin definir)'; Existed=$false; Old=$null } }
            if ($i.Kind -eq 'String') { $same = ([string]$cur -eq [string]$i.Value) } else { $same = ($cur -eq $i.Value) }
            if ($same) { return @{ Status='Aplicado'; Cur=$cur; Existed=$true; Old=$cur } }
            return @{ Status='Pendiente'; Cur=$cur; Existed=$true; Old=$cur }
        }
        'Svc' {
            $s = Get-Service -Name $i.Name -ErrorAction SilentlyContinue
            if (-not $s) { return @{ Status='No existe'; Cur='-'; Existed=$false; Old=$null } }
            $sst = [string]$s.StartType
            if ($sst -eq 'Disabled') { return @{ Status='Aplicado'; Cur=$sst; Existed=$true; Old=$sst } }
            return @{ Status='Pendiente'; Cur=$sst; Existed=$true; Old=$sst }
        }
        'Task' {
            $t = Get-ScheduledTask -TaskPath $i.Path -TaskName $i.Name -ErrorAction SilentlyContinue
            if (-not $t) { return @{ Status='No existe'; Cur='-'; Existed=$false; Old=$null } }
            $tst = [string]$t.State
            if ($tst -eq 'Disabled') { return @{ Status='Aplicado'; Cur=$tst; Existed=$true; Old=$tst } }
            return @{ Status='Pendiente'; Cur=$tst; Existed=$true; Old=$tst }
        }
    }
}

function Get-Label($i) {
    switch ($i.Type) {
        'Reg'  { return ($i.Path + ' : ' + $i.Name) }
        'Svc'  { return ('Servicio ' + $i.Name) }
        'Task' { return ('Tarea ' + $i.Name) }
    }
}

function Set-ItemState($i, $st) {
    switch ($i.Type) {
        'Reg' {
            if (-not (Test-Path $i.Path)) { New-Item -Path $i.Path -Force | Out-Null }
            Set-ItemProperty -Path $i.Path -Name $i.Name -Value $i.Value -Type $i.Kind -ErrorAction Stop
            Add-Backup ([pscustomobject]@{ Type='Reg'; Path=$i.Path; Name=$i.Name; Kind=$i.Kind; Existed=$st.Existed; Old=$st.Old; Label=(Get-Label $i) })
        }
        'Svc' {
            Stop-Service -Name $i.Name -Force -ErrorAction SilentlyContinue
            Set-Service -Name $i.Name -StartupType Disabled -ErrorAction Stop
            Add-Backup ([pscustomobject]@{ Type='Svc'; Name=$i.Name; Old=$st.Old; Label=(Get-Label $i) })
        }
        'Task' {
            Disable-ScheduledTask -TaskPath $i.Path -TaskName $i.Name -ErrorAction Stop | Out-Null
            Add-Backup ([pscustomobject]@{ Type='Task'; Path=$i.Path; Name=$i.Name; Label=(Get-Label $i) })
        }
    }
}

function Invoke-ItemsPhase($n) {
    $its = @($items | Where-Object { $_.Phase -eq $n })
    $rows = @()
    foreach ($i in $its) {
        $st = Get-State $i
        $rows += [pscustomobject]@{ Estado = $st.Status; Actual = $st.Cur; Item = $i.Desc; _i = $i; _s = $st }
    }
    $rows | Format-Table Estado, Actual, Item -AutoSize
    $pend = @($rows | Where-Object { $_.Estado -eq 'Pendiente' })
    Write-Host ("Pendientes: {0} de {1}" -f $pend.Count, $rows.Count) -ForegroundColor Cyan
    if ($Audit -or $pend.Count -eq 0) { return }
    if (-not (Confirm-Si "Aplicar $($pend.Count) cambios de esta fase?")) { Write-Host "Fase omitida."; return }
    foreach ($r in $pend) {
        try { Set-ItemState $r._i $r._s; Write-Host "OK: $($r.Item)" -ForegroundColor Green }
        catch { Write-Host "FALLO: $($r.Item) -> $($_.Exception.Message)" -ForegroundColor Yellow }
    }
}

# ---------- Revertir ----------
if ($Revert) {
    if (-not $isAdmin) { Write-Host "Ejecuta como Administrador." -ForegroundColor Red; exit 1 }
    if (-not (Test-Path $Revert)) { Write-Host "No existe el archivo: $Revert" -ForegroundColor Red; exit 1 }
    $bk = Get-Content $Revert -Raw | ConvertFrom-Json
    foreach ($b in $bk) {
        try {
            switch ($b.Type) {
                'Reg' {
                    if ($b.Existed) { Set-ItemProperty -Path $b.Path -Name $b.Name -Value $b.Old -Type $b.Kind -ErrorAction Stop }
                    else { Remove-ItemProperty -Path $b.Path -Name $b.Name -ErrorAction Stop }
                }
                'Svc'  { Set-Service -Name $b.Name -StartupType $b.Old -ErrorAction Stop }
                'Task' { Enable-ScheduledTask -TaskPath $b.Path -TaskName $b.Name -ErrorAction Stop | Out-Null }
                'Startup' {
                    if ($b.Existed) { Set-ItemProperty -Path $b.Path -Name $b.Name -Value ([Convert]::FromBase64String($b.Old)) -Type Binary -ErrorAction Stop }
                    else { Remove-ItemProperty -Path $b.Path -Name $b.Name -ErrorAction Stop }
                }
                'DefExcl' { Remove-MpPreference -ExclusionPath $b.Path -ErrorAction Stop }
                'File' {
                    if ($b.Existed -and $b.BakPath -and (Test-Path $b.BakPath)) { Copy-Item -Path $b.BakPath -Destination $b.Path -Force -ErrorAction Stop }
                    else { Remove-Item -Path $b.Path -Force -ErrorAction Stop }
                }
            }
            Write-Host "Revertido: $($b.Label)" -ForegroundColor Green
        } catch { Write-Host "Fallo al revertir $($b.Label): $($_.Exception.Message)" -ForegroundColor Yellow }
    }
    Write-Host "Listo. Reinicia para que todo vuelva a su estado." -ForegroundColor Cyan
    exit 0
}

# ---------- Fases con logica propia ----------
function Invoke-Phase1 {
    Write-Host "Crea un punto de restauracion del sistema."
    if ($Audit) { return }
    try {
        Enable-ComputerRestore -Drive "$env:SystemDrive\" -ErrorAction SilentlyContinue
        Checkpoint-Computer -Description "Optimize-Windows $ts" -RestorePointType MODIFY_SETTINGS -ErrorAction Stop -WarningAction SilentlyContinue -WarningVariable cpWarn
        if ($cpWarn) {
            Write-Host "NO se creo uno nuevo: ya existe uno de las ultimas 24 h (sirve igual como respaldo)." -ForegroundColor Yellow
        } else {
            Write-Host "Punto de restauracion creado." -ForegroundColor Green
        }
    } catch {
        Write-Host "No se pudo crear: $($_.Exception.Message)" -ForegroundColor Yellow
        Write-Host "(Windows solo permite uno cada 24 h por defecto.)" -ForegroundColor Yellow
    }
}

function Invoke-Phase3 {
    $cv = 'SOFTWARE\Microsoft\Windows\CurrentVersion'
    $sources = @(
        @{ Run = "HKCU:\$cv\Run"; App = "HKCU:\$cv\Explorer\StartupApproved\Run" },
        @{ Run = "HKLM:\$cv\Run"; App = "HKLM:\$cv\Explorer\StartupApproved\Run" },
        @{ Run = "HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run"; App = "HKLM:\$cv\Explorer\StartupApproved\Run32" }
    )
    $plan = @()
    foreach ($s in $sources) {
        if (-not (Test-Path $s.Run)) { continue }
        foreach ($nm in (Get-Item $s.Run).GetValueNames()) {
            if ([string]::IsNullOrEmpty($nm)) { continue }
            $keep = $false
            foreach ($k in $KeepStartup) { if ($nm -like "*$k*") { $keep = $true } }
            if ($keep) { continue }
            $old = $null
            if (Test-Path $s.App) { $old = (Get-ItemProperty -Path $s.App -Name $nm -ErrorAction SilentlyContinue).$nm }
            $isOff = ($null -ne $old -and $old.Length -gt 0 -and ($old[0] % 2) -eq 1)
            $plan += [pscustomobject]@{ Name = $nm; App = $s.App; Old = $old; Off = $isOff }
        }
    }
    Write-Host "Inicio (se conservan: $($KeepStartup -join ', '))" -ForegroundColor Cyan
    foreach ($p in $plan) { $e = 'ACTIVO'; if ($p.Off) { $e = 'ya desactivado' }; Write-Host ("  {0,-28} {1}" -f $p.Name, $e) }
    $pendS = @($plan | Where-Object { -not $_.Off })

    $appPatterns = @('MSTeams','Microsoft.OneDriveSync','Microsoft.OneDrive.Photos','Microsoft.Office.ActionsServer','Microsoft.OfficePushNotificationUtility','MicrosoftWindows.NarratorExtension-*','MicrosoftWindows.NarratorScript.*')
    $found = @()
    foreach ($pat in $appPatterns) { $found += @(Get-AppxPackage -AllUsers -Name $pat -ErrorAction SilentlyContinue) }
    Write-Host "Apps de Microsoft a quitar:" -ForegroundColor Cyan
    if ($found.Count -eq 0) { Write-Host "  (ninguna instalada)" } else { $found | ForEach-Object { "  $($_.Name)" } }

    if ($Audit) { return }

    if ($pendS.Count -gt 0 -and (Confirm-Si "Desactivar $($pendS.Count) programas de inicio? (reversible)")) {
        foreach ($p in $pendS) {
            try {
                if (-not (Test-Path $p.App)) { New-Item -Path $p.App -Force | Out-Null }
                $bytes = [byte[]](3,0,0,0,0,0,0,0,0,0,0,0)
                Set-ItemProperty -Path $p.App -Name $p.Name -Value $bytes -Type Binary -ErrorAction Stop
                $oldB64 = $null
                if ($null -ne $p.Old) { $oldB64 = [Convert]::ToBase64String([byte[]]$p.Old) }
                Add-Backup ([pscustomobject]@{ Type='Startup'; Path=$p.App; Name=$p.Name; Existed=($null -ne $p.Old); Old=$oldB64; Label="Inicio: $($p.Name)" })
                Write-Host "OK: $($p.Name)" -ForegroundColor Green
            } catch { Write-Host "FALLO: $($p.Name) -> $($_.Exception.Message)" -ForegroundColor Yellow }
        }
    }
    if ($found.Count -gt 0 -and (Confirm-Si "Quitar $($found.Count) paquetes de Microsoft? (NO se revierte con el respaldo)")) {
        foreach ($a in $found) {
            try { Remove-AppxPackage -Package $a.PackageFullName -AllUsers -ErrorAction Stop; Write-Host "OK: $($a.Name)" -ForegroundColor Green }
            catch { Write-Host "FALLO: $($a.Name) -> $($_.Exception.Message)" -ForegroundColor Yellow }
        }
    }
}

function Invoke-Phase5 {
    Write-Host "Borra temporales del usuario y de Windows, ejecuta DISM StartComponentCleanup (puede tardar varios minutos) y hace TRIM en los volumenes que lo soporten."
    Write-Host "NO se revierte."
    if ($Audit) { return }
    if (-not (Confirm-Si "Ejecutar la limpieza?")) { Write-Host "Fase omitida."; return }
    foreach ($d in @($env:TEMP, "$env:SystemRoot\Temp")) {
        if (Test-Path $d) {
            Get-ChildItem -Path $d -Force -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
            Write-Host "Temporales limpiados: $d" -ForegroundColor Green
        }
    }
    Write-Host "DISM StartComponentCleanup (espera)..." -ForegroundColor Cyan
    & dism.exe /Online /Cleanup-Image /StartComponentCleanup
    foreach ($v in @(Get-Volume | Where-Object { $_.DriveLetter -and $_.DriveType -eq 'Fixed' })) {
        try { Optimize-Volume -DriveLetter $v.DriveLetter -ReTrim -ErrorAction Stop; Write-Host "TRIM OK: $($v.DriveLetter):" -ForegroundColor Green }
        catch { Write-Host "TRIM omitido en $($v.DriveLetter): $($_.Exception.Message)" -ForegroundColor Yellow }
    }
}

function Invoke-Phase6 {
    if ($DefenderPaths.Count -eq 0) {
        Write-Host "Indica las carpetas: -DefenderPaths 'D:\Unity','D:\SteamLibrary'" -ForegroundColor Yellow
        Write-Host "Solo excluye carpetas de confianza: dejan de escanearse."
        return
    }
    $cur = @((Get-MpPreference).ExclusionPath)
    $todo = @()
    foreach ($p in $DefenderPaths) {
        if (-not (Test-Path $p)) { Write-Host "No existe, se omite: $p" -ForegroundColor Yellow; continue }
        if ($cur -contains $p) { Write-Host "Ya excluida: $p" -ForegroundColor Green; continue }
        $todo += $p
    }
    $todo | ForEach-Object { Write-Host "  Pendiente: $_" }
    if ($Audit -or $todo.Count -eq 0) { return }
    if (-not (Confirm-Si "Excluir $($todo.Count) carpetas del escaneo de Defender?")) { Write-Host "Fase omitida."; return }
    foreach ($p in $todo) {
        try {
            Add-MpPreference -ExclusionPath $p -ErrorAction Stop
            Add-Backup ([pscustomobject]@{ Type='DefExcl'; Path=$p; Label="Exclusion Defender: $p" })
            Write-Host "OK: $p" -ForegroundColor Green
        } catch { Write-Host "FALLO: $p -> $($_.Exception.Message)" -ForegroundColor Yellow }
    }
}

function Invoke-Phase7 {
    if ($WslMemoryGB -le 0) {
        Write-Host "Indica la RAM: -WslMemoryGB 6  (una buena base es la mitad de tu RAM)" -ForegroundColor Yellow
        return
    }
    $f = Join-Path $env:USERPROFILE '.wslconfig'
    $existed = Test-Path $f
    Write-Host "Se escribira memory=${WslMemoryGB}GB en $f"
    if ($Audit) { return }
    if (-not (Confirm-Si "Aplicar?")) { Write-Host "Fase omitida."; return }
    $bakPath = $null
    $txt = ''
    if ($existed) {
        $bakPath = "$f.bak_$ts"
        Copy-Item -Path $f -Destination $bakPath -Force
        $txt = Get-Content -Path $f -Raw
        if ($null -eq $txt) { $txt = '' }
    }
    $line = "memory=${WslMemoryGB}GB"
    if ($txt -match '(?im)^\s*memory\s*=.*$') {
        $new = [regex]::Replace($txt, '(?im)^\s*memory\s*=.*$', $line)
    } elseif ($txt -match '(?im)^\s*\[wsl2\]\s*$') {
        $new = [regex]::Replace($txt, '(?im)^(\s*\[wsl2\]\s*)$', ('$1' + "`r`n" + $line))
    } else {
        $new = $txt.TrimEnd() + "`r`n[wsl2]`r`n" + $line + "`r`n"
    }
    Set-Content -Path $f -Value $new -Encoding ASCII
    Add-Backup ([pscustomobject]@{ Type='File'; Path=$f; Existed=$existed; BakPath=$bakPath; Label="Archivo $f" })
    Write-Host "Listo. Ejecuta 'wsl --shutdown' y reinicia Docker Desktop para que aplique." -ForegroundColor Green
}

# ---------- Orquestador ----------
if ($All) { $Phase = 1..7 }
if (-not $Phase) {
    Write-Host "`nFases disponibles:" -ForegroundColor Cyan
    $phases | ForEach-Object { Write-Host ("  {0}  {1}" -f $_.N, $_.Name) }
    Write-Host "`nEjemplos:"
    Write-Host "  .\Optimize-Windows.ps1 -Phase 2 -Audit"
    Write-Host "  .\Optimize-Windows.ps1 -Phase 1,2,3,4"
    Write-Host "  .\Optimize-Windows.ps1 -All -DefenderPaths 'D:\Unity' -WslMemoryGB 6"
    exit 0
}
if (-not $Audit -and -not $isAdmin) { Write-Host "Ejecuta PowerShell como Administrador." -ForegroundColor Red; exit 1 }

foreach ($n in ($Phase | Sort-Object -Unique)) {
    $pn = $phases | Where-Object { $_.N -eq $n }
    if (-not $pn) { Write-Host "Fase invalida: $n" -ForegroundColor Red; continue }
    Write-Host "`n===== FASE $($pn.N): $($pn.Name) =====" -ForegroundColor Cyan
    switch ($n) {
        1 { Invoke-Phase1 }
        2 { Invoke-ItemsPhase 2 }
        3 { Invoke-Phase3 }
        4 { Invoke-ItemsPhase 4 }
        5 { Invoke-Phase5 }
        6 { Invoke-Phase6 }
        7 { Invoke-Phase7 }
    }
    Save-Backup "fase$n"
}
Write-Host "`nTerminado. Reinicia para que todos los cambios surtan efecto." -ForegroundColor Cyan
