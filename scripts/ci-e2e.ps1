# Prueba completa con permisos de administrador: aplicar, comprobar, revertir y comparar.
# CAMBIA EL SISTEMA: solo para maquinas desechables (GitHub Actions).
param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'
if ($env:CI -ne 'true') { throw 'Solo se ejecuta en CI.' }

$Exe = (Resolve-Path $Exe).Path
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$approved = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'
$wsl = Join-Path $env:USERPROFILE '.wslconfig'
$excl = Join-Path $env:RUNNER_TEMP 'carpeta con espacios'
New-Item -ItemType Directory -Force $excl | Out-Null
if (-not (Test-Path $run)) { New-Item -Path $run -Force | Out-Null }
New-ItemProperty -Path $run -Name 'winlite-e2e' -Value 'notepad.exe' -Force | Out-Null

function Invoke-Winlite {
    $out = & $Exe @args | Out-String
    Write-Host $out
    if ($LASTEXITCODE -ne 0) { throw "winlite $args -> codigo $LASTEXITCODE" }
    $out
}

function Get-Snapshot {
    $lines = @((Invoke-Winlite audit --phase '2,3,4') -split "`r?`n" | Where-Object { $_ -notmatch '^\s*$' })
    $lines += Get-ChildItem 'HKLM:\SYSTEM\CurrentControlSet\Services' -ErrorAction SilentlyContinue |
        Where-Object { $_.PSChildName -in 'DiagTrack','dmwappushservice','WerSvc','MapsBroker','lfsvc','RetailDemo','RemoteRegistry','Fax' } |
        ForEach-Object { '{0} start={1} delayed={2}' -f $_.PSChildName, $_.GetValue('Start'), $_.GetValue('DelayedAutostart') }
    $bytes = (Get-ItemProperty -Path $approved -ErrorAction SilentlyContinue).'winlite-e2e'
    $lines += "approved=$($bytes -join ',')"
    $lines += "defender=$(@((Get-MpPreference).ExclusionPath) -contains $excl)"
    $lines += "wslconfig=$(Test-Path $wsl)"
    $lines
}

$before = Get-Snapshot
$backups = Join-Path (Split-Path $Exe) 'backups'
Remove-Item -Recurse -Force $backups -ErrorAction SilentlyContinue

Invoke-Winlite apply --phase '2,3,4,6,7' --yes --defender-path $excl --wsl-memory-gb 4 | Out-Null

$after = Invoke-Winlite audit --phase '2,4'
if ($after -match '\[PEND\]') { throw 'Quedaron cambios pendientes despues de aplicar.' }
if (@((Get-MpPreference).ExclusionPath) -notcontains $excl) { throw 'No se agrego la exclusion de Defender.' }
if ((Get-Content $wsl -Raw) -notmatch 'memory=4GB') { throw 'No se escribio .wslconfig.' }
if ((Get-ItemProperty $approved).'winlite-e2e'[0] -ne 3) { throw 'No se desactivo el programa de inicio.' }

$files = @(Get-ChildItem $backups -Filter *.json | Sort-Object Name -Descending)
if ($files.Count -lt 4) { throw "Faltan respaldos: $($files.Count)" }
foreach ($f in $files) { Invoke-Winlite revert $f.FullName | Out-Null }

$diff = Compare-Object $before (Get-Snapshot)
if ($diff) { $diff | Format-Table -AutoSize | Out-String | Write-Host; throw 'Revertir no dejo el sistema como estaba.' }

Remove-ItemProperty -Path $run -Name 'winlite-e2e'
Remove-Item -Recurse -Force $backups
# ---------- Navegadores y plan de energia ----------
$states = @("$env:LOCALAPPDATA\Google\Chrome\User Data\Local State",
            "$env:LOCALAPPDATA\Microsoft\Edge\User Data\Local State")
foreach ($s in $states) {
    if (-not (Test-Path $s)) {
        New-Item -ItemType Directory -Force (Split-Path $s) | Out-Null
        [IO.File]::WriteAllText($s, '{}')
    }
}

function Get-BrowserSnapshot {
    foreach ($k in 'HKLM:\SOFTWARE\Policies\Google\Chrome', 'HKLM:\SOFTWARE\Policies\Microsoft\Edge') {
        $item = Get-Item $k -ErrorAction SilentlyContinue
        if ($item) { $item.GetValueNames() | Sort-Object | ForEach-Object { "$k $_=$($item.GetValue($_))" } }
    }
    foreach ($s in $states) {
        $labs = (Get-Content $s -Raw -Encoding UTF8 | ConvertFrom-Json).browser.enabled_labs_experiments
        "$s flags=$($labs -join ',')"
    }
    "plan=$([regex]::Match((powercfg /getactivescheme | Out-String), '[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}').Value)"
}

$before = @(Get-BrowserSnapshot)
Invoke-Winlite browsers --apply --all --yes --close | Out-Null
$after = Invoke-Winlite browsers --only 'chrome,edge'
if ($after -match '\[PEND\]') { throw 'Quedaron ajustes de navegador pendientes.' }
Invoke-Winlite power --apply --yes | Out-Null
if ((Invoke-Winlite power) -notmatch 'ya esta activo') { throw 'No se activo Maximo rendimiento.' }

$files = @(Get-ChildItem $backups -Filter *.json)
if ($files.Count -lt 1) { throw 'Faltan respaldos de navegadores.' }
foreach ($f in $files) { Invoke-Winlite revert $f.FullName | Out-Null }

$diff = Compare-Object $before @(Get-BrowserSnapshot)
if ($diff) { $diff | Format-Table -AutoSize | Out-String -Width 200 | Write-Host; throw 'Revertir navegadores/energia no restauro el estado.' }
Remove-Item -Recurse -Force $backups
Write-Host 'OK: aplicar y revertir verificados.'
