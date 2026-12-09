#Requires -Version 5.1
<#
.SYNOPSIS
    Installe JDR Tool avec un de ses installeurs Windows, essaie l'application
    installée dans sa vraie fenêtre, puis la désinstalle.

.DESCRIPTION
    Prévu pour une machine vierge de l'intégration continue. L'installeur est
    lancé en mode silencieux, avec ses réglages par défaut :
      - le .exe installe pour l'utilisateur courant ;
      - le .msi installe pour toute la machine et exige les droits
        d'administrateur.

    L'essai vérifie ensuite que :
      - l'installeur et l'exécutable installé sont signés par la clé du projet ;
      - l'application démarre, ouvre sa fenêtre, et que son serveur embarqué
        répond ;
      - une campagne se crée par le formulaire, dans la fenêtre elle-même
        (scripts/ci/windows-window.mjs, qui exige Node.js 22 ou plus récent) ;
      - l'application se ferme proprement et retrouve la campagne au lancement
        suivant ;
      - la désinstallation retire le programme.

    Les données de l'essai vont dans un dossier temporaire : celles de
    l'utilisateur ne sont jamais touchées. Le script refuse de tourner si
    JDR Tool est déjà installé.

    La fenêtre est pilotée par le port de débogage de son moteur d'affichage
    (WebView2), demandé par une variable d'environnement. Quand l'essai tourne
    avec des droits élevés (c'est le cas dans l'intégration continue, et le
    .msi l'exige), WebView2 ignore cette variable : l'essai écrit alors, le
    temps du premier lancement, la stratégie équivalente de la machine (HKLM)
    pour jdr-tool.exe, puis la retire.

.EXAMPLE
    .\scripts\ci\windows-install-smoke.ps1 -Installer JDR-Tool_0.1.0_windows_x64-setup.exe -OutDir essai
#>
[CmdletBinding()]
param(
    # JDR-Tool_…_windows_x64-setup.exe ou JDR-Tool_…_windows_x64.msi ; un motif
    # (*_windows_x64.msi) convient s'il désigne un seul fichier.
    [Parameter(Mandatory)]
    [string]$Installer,

    # Dossier où ranger les captures d'écran et le journal de l'application.
    [Parameter(Mandatory)]
    [string]$OutDir,

    # Installeur .exe seulement : installe dans ce dossier, sans raccourcis, au
    # lieu de l'emplacement par défaut.
    [string]$InstallDir
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
# La barre de progression de Windows PowerShell ralentit beaucoup les requêtes.
$ProgressPreference = 'SilentlyContinue'

. (Join-Path (Split-Path -Parent $PSScriptRoot) 'signing\SigningTools.ps1')

$productName = 'JDR Tool'
$publisher = 'BlaMacfly'
$api = 'http://127.0.0.1:17878/api'
$debugPort = 9340
$campaign = 'Campagne créée dans la fenêtre Windows'
# Pour un programme lancé avec des droits élevés, WebView2 ignore la variable
# d'environnement qui ouvre son port de pilotage, comme les réglages de
# l'utilisateur : seule la stratégie de la machine est écoutée.
$policyKey = 'HKLM:\SOFTWARE\Policies\Microsoft\Edge\WebView2\AdditionalBrowserArguments'
$policyName = 'jdr-tool.exe'
# Clés de registre créées par l'essai, de la plus profonde à la plus haute.
$policyKeysCreated = @()
$policyValueSet = $false
$identity = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
$administrator = $identity.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)

function Write-Step {
    param([string]$Message)
    Write-Host ''
    Write-Host "== $Message"
}

# Les entrées « Programmes installés » de JDR Tool, pour l'utilisateur comme
# pour la machine.
function Get-InstalledEntry {
    $roots = @(
        'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
        'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
        'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'
    )
    foreach ($root in $roots) {
        if (Test-Path -LiteralPath $root) {
            Get-ChildItem -LiteralPath $root | Where-Object { $_.GetValue('DisplayName') -eq $productName }
        }
    }
}

# Lance un programme et attend sa fin ; renvoie son code de sortie.
function Invoke-AndWait {
    param(
        [Parameter(Mandatory)][string]$FilePath,
        [string[]]$Arguments = @(),
        [int]$TimeoutSeconds = 600
    )
    $process = Start-Process -FilePath $FilePath -ArgumentList $Arguments -PassThru
    # Sans cette lecture, Windows PowerShell peut perdre le code de sortie.
    $null = $process.Handle
    if (-not $process.WaitForExit($TimeoutSeconds * 1000)) {
        $process.Kill()
        throw "« $FilePath » ne se termine pas."
    }
    $process.ExitCode
}

# Lit une réponse JSON du serveur embarqué. Windows PowerShell décode mal
# l'UTF-8 quand la réponse n'annonce pas son encodage : on le fait soi-même.
function Get-Json {
    param(
        [Parameter(Mandatory)][string]$Uri,
        [Microsoft.PowerShell.Commands.WebRequestSession]$Session
    )
    $options = @{ Uri = $Uri; UseBasicParsing = $true; TimeoutSec = 5 }
    if ($Session) { $options.WebSession = $Session }
    $response = Invoke-WebRequest @options
    $response.RawContentStream.Position = 0
    $text = [System.Text.Encoding]::UTF8.GetString($response.RawContentStream.ToArray())
    ConvertFrom-Json -InputObject $text
}

# Ouvre la session du MJ, comme le fait la fenêtre : sur la machine qui
# exécute le serveur, la connexion locale ne demande pas de mot de passe.
function Open-GmSession {
    $null = Invoke-WebRequest -Uri "$api/auth/gm/local" -Method Post -ContentType 'application/json' `
        -Body '{}' -UseBasicParsing -TimeoutSec 5 -SessionVariable 'gmSession'
    $gmSession
}

# Demande à WebView2, par la stratégie de la machine, d'ouvrir son port de
# pilotage pour jdr-tool.exe.
function Set-MachinePolicy {
    $missing = @()
    $path = $policyKey
    while (-not (Test-Path -LiteralPath $path)) {
        $missing += $path
        $path = Split-Path -Parent $path
    }
    if ($missing.Count -eq 0) {
        if ($null -ne (Get-Item -LiteralPath $policyKey).GetValue($policyName)) {
            throw "Une stratégie WebView2 existe déjà pour $policyName : l'essai n'y touche pas."
        }
    } else {
        # -Force crée aussi les clés intermédiaires. Sur une clé existante, il
        # en effacerait les valeurs : il n'est employé que si elle manque.
        $null = New-Item -Path $policyKey -Force
        $script:policyKeysCreated = $missing
    }
    Set-ItemProperty -LiteralPath $policyKey -Name $policyName -Value "--remote-debugging-port=$debugPort"
    $script:policyValueSet = $true
}

# Retire la stratégie posée par l'essai, et les clés qu'il a créées si elles
# sont restées vides.
function Remove-MachinePolicy {
    if ($script:policyValueSet) {
        Remove-ItemProperty -LiteralPath $policyKey -Name $policyName -ErrorAction SilentlyContinue
        $script:policyValueSet = $false
    }
    foreach ($key in $script:policyKeysCreated) {
        if (-not (Test-Path -LiteralPath $key)) { continue }
        $item = Get-Item -LiteralPath $key
        if ($item.SubKeyCount -eq 0 -and $item.ValueCount -eq 0) {
            Remove-Item -LiteralPath $key -Force -ErrorAction SilentlyContinue
        }
    }
    $script:policyKeysCreated = @()
}

function Start-Application {
    param(
        [Parameter(Mandatory)][string]$Path,
        [switch]$Debuggable
    )
    if ($Debuggable) {
        $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$debugPort"
        if ($administrator) {
            Set-MachinePolicy
            Write-Host 'Droits élevés : port de pilotage demandé par la stratégie de la machine.'
        }
    } else {
        $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $null
        Remove-MachinePolicy
    }
    $process = Start-Process -FilePath $Path -PassThru
    $null = $process.Handle
    foreach ($attempt in 1..360) {
        try {
            $null = Get-Json -Uri "$api/health"
            return $process
        } catch {
            if ($process.HasExited) {
                throw "L'application s'est arrêtée avant d'être prête (code $($process.ExitCode))."
            }
            Start-Sleep -Milliseconds 500
        }
    }
    $process.Kill()
    throw "Le serveur embarqué de l'application ne répond pas."
}

# Ferme la fenêtre comme le ferait l'utilisateur et attend l'arrêt du programme.
function Stop-Application {
    param([Parameter(Mandatory)]$Process)
    foreach ($attempt in 1..120) {
        $Process.Refresh()
        if ($Process.HasExited -or $Process.MainWindowHandle -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 500
    }
    if ($Process.HasExited) {
        throw "L'application s'est arrêtée toute seule (code $($Process.ExitCode))."
    }
    if ($Process.MainWindowHandle -eq [IntPtr]::Zero) {
        $Process.Kill()
        throw "L'application n'a pas ouvert de fenêtre."
    }
    Write-Host "Fenêtre : « $($Process.MainWindowTitle) »"
    $null = $Process.CloseMainWindow()
    if (-not $Process.WaitForExit(30000)) {
        $Process.Kill()
        throw "L'application ne s'est pas arrêtée à la fermeture de sa fenêtre."
    }
    if ($Process.ExitCode -ne 0) {
        throw "L'application s'est arrêtée avec le code $($Process.ExitCode)."
    }
    Write-Host 'Fermeture propre (code 0).'
}

# Après un échec : ce que l'on peut savoir de l'application et de la machine,
# pour comprendre sans avoir à relancer l'essai.
function Write-Diagnostics {
    param($Process)
    Write-Step 'Diagnostic'
    try {
        Write-Host "Session         : $((Get-Process -Id $PID).SessionId) ; interactive : $([Environment]::UserInteractive)"
        if ($Process) {
            $Process.Refresh()
            if ($Process.HasExited) {
                Write-Host "Application     : arrêtée (code $($Process.ExitCode))"
            } else {
                Write-Host "Application     : en cours ; fenêtre $($Process.MainWindowHandle) « $($Process.MainWindowTitle) » ; répond : $($Process.Responding)"
            }
        } else {
            Write-Host 'Application     : non lancée'
        }
        $runtime = Get-ItemProperty -ErrorAction SilentlyContinue -Path @(
            'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
            'HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
            'HKCU:\Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
        ) | Select-Object -First 1
        Write-Host "WebView2        : $(if ($runtime) { $runtime.pv } else { 'introuvable' })"
        $profile = Join-Path $env:LOCALAPPDATA 'io.github.blamacfly.jdrtool'
        Write-Host "Profil WebView2 : $profile ; présent : $(Test-Path -LiteralPath $profile)"
        Get-CimInstance -ClassName Win32_Process -Filter "Name = 'jdr-tool.exe' OR Name = 'msedgewebview2.exe'" | ForEach-Object {
            $line = "$($_.CommandLine)"
            if ($line.Length -gt 260) { $line = $line.Substring(0, 260) + '…' }
            Write-Host "Processus       : $($_.ProcessId) (parent $($_.ParentProcessId), session $($_.SessionId)) $line"
        }
        Get-NetTCPConnection -State Listen -ErrorAction SilentlyContinue |
            Where-Object { $_.LocalPort -in 17878, $debugPort } |
            ForEach-Object { Write-Host "Port à l'écoute : $($_.LocalAddress):$($_.LocalPort) (processus $($_.OwningProcess))" }
        Write-Host "Stratégie       : $(if ($script:policyValueSet) { 'posée pour ' + $policyName } else { 'non posée' })"
        Get-WinEvent -ErrorAction SilentlyContinue -FilterHashtable @{ LogName = 'Application'; StartTime = $started; Level = 1, 2, 3 } |
            Where-Object { $_.Message -match 'jdr-tool|msedgewebview2|WebView2' } |
            Select-Object -First 5 |
            ForEach-Object { Write-Host "Journal Windows : $($_.TimeCreated.ToString('HH:mm:ss')) $($_.ProviderName) : $((($_.Message -split '\r?\n') | Select-Object -First 8) -join ' | ')" }

        # L'écran n'est photographié que dans l'intégration continue : ailleurs,
        # c'est le bureau de quelqu'un.
        if ($env:GITHUB_ACTIONS -eq 'true') {
            Add-Type -AssemblyName System.Windows.Forms, System.Drawing
            $bounds = [System.Windows.Forms.SystemInformation]::VirtualScreen
            $bitmap = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height
            $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
            $graphics.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
            $capture = Join-Path $OutDir 'ecran-echec.png'
            $bitmap.Save($capture, [System.Drawing.Imaging.ImageFormat]::Png)
            $graphics.Dispose()
            $bitmap.Dispose()
            Write-Host "Écran           : $($bounds.Width) x $($bounds.Height), capture dans $capture"
        }
    } catch {
        Write-Host "Diagnostic incomplet : $($_.Exception.Message)"
    }
}

$found = @(Resolve-Path -Path $Installer)
if ($found.Count -ne 1) {
    throw "Un seul installeur était attendu pour « $Installer » ; trouvé : $($found.Count)."
}
$installerPath = $found[0].Path
$kind = [System.IO.Path]::GetExtension($installerPath).ToLowerInvariant()
if ($kind -notin '.exe', '.msi') {
    throw "Installeur inattendu : $installerPath"
}
if ($InstallDir -and $kind -ne '.exe') {
    throw '-InstallDir ne vaut que pour l''installeur .exe.'
}
$expectedVersion = [regex]::Match([System.IO.Path]::GetFileName($installerPath), '_(\d+\.\d+\.\d+)_').Groups[1].Value
$null = New-Item -ItemType Directory -Force -Path $OutDir
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path
$certificate = Get-PublishedCertificate
$dataDir = Join-Path ([System.IO.Path]::GetTempPath()) ('jdr-tool-essai-' + [Guid]::NewGuid().ToString('N'))
$previousDataDir = $env:JDR_DATA_DIR
$previousBrowserArguments = $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
$app = $null
$installed = $false
$location = $null
$started = Get-Date
# L'installeur .exe retient le dossier d'installation choisi, pour le proposer
# de nouveau plus tard ; son désinstalleur le conserve. L'essai remet ce
# réglage dans son état d'origine.
$memoryKey = "HKCU:\Software\$publisher\$productName"
$memoryExisted = Test-Path -LiteralPath $memoryKey
$previousMemory = if ($memoryExisted) { (Get-Item -LiteralPath $memoryKey).GetValue('') } else { $null }

try {
    Write-Step 'Machine'
    $system = Get-CimInstance -ClassName Win32_OperatingSystem
    Write-Host "$($system.Caption) $($system.Version)"
    if (-not (Get-Command node -ErrorAction SilentlyContinue)) {
        throw 'Node.js est introuvable : il pilote la fenêtre de l''application.'
    }
    if (@(Get-InstalledEntry).Count -gt 0) {
        throw "$productName est déjà installé sur cette machine : l'essai ne touche pas à une installation existante."
    }
    Write-Host "Droits élevés : $(if ($administrator) { 'oui' } else { 'non' })"
    if ($kind -eq '.msi' -and -not $administrator) {
        throw 'Le MSI installe pour toute la machine : il faut les droits d''administrateur.'
    }

    Write-Step "Installeur $([System.IO.Path]::GetFileName($installerPath))"
    Assert-AuthenticodeSignature -Path $installerPath -Certificate $certificate
    Write-Host "Signé par la clé du projet (certificat $($certificate.Thumbprint))"

    Write-Step 'Installation silencieuse'
    $installed = $true
    if ($kind -eq '.exe') {
        $arguments = @('/S')
        if ($InstallDir) {
            # /D doit venir en dernier, sans guillemets.
            $arguments += @('/NS', "/D=$InstallDir")
        }
        $code = Invoke-AndWait -FilePath $installerPath -Arguments $arguments
    } else {
        $log = Join-Path $OutDir 'installation-msi.log'
        $code = Invoke-AndWait -FilePath 'msiexec.exe' `
            -Arguments '/i', "`"$installerPath`"", '/qn', '/norestart', '/l*v', "`"$log`""
    }
    if ($code -ne 0) {
        throw "L'installation a échoué (code $code)."
    }

    $entries = @(Get-InstalledEntry)
    if ($entries.Count -ne 1) {
        throw "Une entrée « $productName » était attendue dans les programmes installés ; trouvé : $($entries.Count)."
    }
    $entry = $entries[0]
    $location = "$($entry.GetValue('InstallLocation'))".Trim('"').TrimEnd('\')
    if (-not $location) {
        $location = Join-Path $env:ProgramFiles $productName
    }
    $exe = Join-Path $location 'jdr-tool.exe'
    Write-Host "Programme installé : $($entry.GetValue('DisplayName')) $($entry.GetValue('DisplayVersion')), éditeur « $($entry.GetValue('Publisher')) »"
    Write-Host "Emplacement        : $location"
    if (-not (Test-Path -LiteralPath $exe)) {
        throw "L'exécutable installé est introuvable : $exe"
    }
    if ($expectedVersion -and "$($entry.GetValue('DisplayVersion'))" -ne $expectedVersion) {
        throw "La version installée est « $($entry.GetValue('DisplayVersion')) » au lieu de « $expectedVersion »."
    }
    Assert-AuthenticodeSignature -Path $exe -Certificate $certificate
    Write-Host "jdr-tool.exe installé : signé par la clé du projet"

    Write-Step 'Premier lancement'
    $env:JDR_DATA_DIR = $dataDir
    $app = Start-Application -Path $exe -Debuggable
    $health = Get-Json -Uri "$api/health"
    Write-Host "Serveur embarqué : $($health.name) $($health.version)"
    if ($expectedVersion -and $health.version -ne $expectedVersion) {
        throw "L'application annonce la version « $($health.version) » au lieu de « $expectedVersion »."
    }

    Write-Step 'Parcours dans la fenêtre'
    # Seul le code de retour de node fait foi : avec une sortie d'erreur
    # redirigée, Windows PowerShell prendrait pour un échec la moindre ligne
    # que node y écrit.
    & {
        $ErrorActionPreference = 'Continue'
        & node (Join-Path $PSScriptRoot 'windows-window.mjs') $debugPort $OutDir $campaign
    }
    if ($LASTEXITCODE -ne 0) {
        throw "Le parcours dans la fenêtre a échoué (code $LASTEXITCODE)."
    }
    $gm = Open-GmSession
    $names = @(Get-Json -Uri "$api/campaigns" -Session $gm | ForEach-Object { $_.name })
    if ($names -notcontains $campaign) {
        throw "La campagne créée dans la fenêtre n'est pas enregistrée : $($names -join ', ')"
    }
    Write-Host "Campagne enregistrée : $campaign"
    Stop-Application -Process $app
    $app = $null

    Write-Step 'Second lancement'
    $app = Start-Application -Path $exe
    # La session ouverte au premier lancement est toujours valable.
    $names = @(Get-Json -Uri "$api/campaigns" -Session $gm | ForEach-Object { $_.name })
    if ($names -notcontains $campaign) {
        throw 'La campagne a disparu entre deux lancements.'
    }
    Write-Host "Campagne retrouvée : $campaign"
    Stop-Application -Process $app
    $app = $null
} catch {
    Write-Diagnostics -Process $app
    throw
} finally {
    if ($app -and -not $app.HasExited) {
        $app.Kill()
    }
    $env:JDR_DATA_DIR = $previousDataDir
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $previousBrowserArguments
    Remove-MachinePolicy
    $logFile = Join-Path $dataDir 'jdr-tool.log'
    if (Test-Path -LiteralPath $logFile) {
        Copy-Item -LiteralPath $logFile -Destination (Join-Path $OutDir 'jdr-tool.log')
    }

    # La désinstallation a lieu même après un échec, pour laisser la machine
    # dans l'état où elle était.
    if ($installed) {
        Write-Step 'Désinstallation silencieuse'
        if ($kind -eq '.exe') {
            $uninstaller = if ($location) { Join-Path $location 'uninstall.exe' } else { $null }
            if ($uninstaller -and (Test-Path -LiteralPath $uninstaller)) {
                # Le désinstalleur se recopie ailleurs et rend la main aussitôt :
                # on attend ensuite que le programme ait disparu.
                $null = Invoke-AndWait -FilePath $uninstaller -Arguments '/S'
            }
        } else {
            $null = Invoke-AndWait -FilePath 'msiexec.exe' -Arguments '/x', "`"$installerPath`"", '/qn', '/norestart'
        }
        foreach ($attempt in 1..240) {
            $remaining = @(Get-InstalledEntry).Count -gt 0 -or ($location -and (Test-Path -LiteralPath $location))
            if (-not $remaining) { break }
            Start-Sleep -Milliseconds 500
        }
        if ($kind -eq '.exe') {
            if ($memoryExisted) {
                Set-Item -LiteralPath $memoryKey -Value $previousMemory
            } elseif (Test-Path -LiteralPath $memoryKey) {
                Remove-Item -LiteralPath $memoryKey -Recurse -Force
                $parent = Split-Path -Parent $memoryKey
                if (-not (Get-ChildItem -LiteralPath $parent) -and -not (Get-Item -LiteralPath $parent).GetValueNames()) {
                    Remove-Item -LiteralPath $parent -Force
                }
            }
        }
    }
    if (Test-Path -LiteralPath $dataDir) {
        Remove-Item -LiteralPath $dataDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}

if (@(Get-InstalledEntry).Count -gt 0) {
    throw "$productName figure encore dans les programmes installés après la désinstallation."
}
if (Test-Path -LiteralPath (Join-Path $location 'jdr-tool.exe')) {
    throw "L'exécutable est encore là après la désinstallation : $location"
}
if (Test-Path -LiteralPath $location) {
    $left = @(Get-ChildItem -LiteralPath $location -Recurse -File | ForEach-Object { $_.Name })
    if ($left.Count -gt 0) {
        throw "La désinstallation a laissé des fichiers dans $location : $($left -join ', ')"
    }
}
Write-Host 'Programme retiré : plus d''entrée dans les programmes installés, plus de fichiers.'
Write-Host ''
Write-Host 'Essai de l''installeur réussi.'
