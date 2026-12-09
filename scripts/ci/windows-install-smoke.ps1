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
    param([Parameter(Mandatory)][string]$Uri)
    $response = Invoke-WebRequest -Uri $Uri -UseBasicParsing -TimeoutSec 5
    $response.RawContentStream.Position = 0
    $text = [System.Text.Encoding]::UTF8.GetString($response.RawContentStream.ToArray())
    ConvertFrom-Json -InputObject $text
}

function Start-Application {
    param(
        [Parameter(Mandatory)][string]$Path,
        [switch]$Debuggable
    )
    if ($Debuggable) {
        $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$debugPort"
    } else {
        $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $null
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
    $identity = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
    $administrator = $identity.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    if ($kind -eq '.msi' -and -not $administrator) {
        throw 'Le MSI installe pour toute la machine : il faut les droits d''administrateur.'
    }

    Write-Step "Installeur $([System.IO.Path]::GetFileName($installerPath))"
    Assert-AuthenticodeSignature -Path $installerPath -Certificate $certificate
    Write-Host "Signé par $($certificate.Subject)"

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
    Write-Host "jdr-tool.exe installé : signé par $($certificate.Subject)"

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
    $names = @(Get-Json -Uri "$api/campaigns" | ForEach-Object { $_.name })
    if ($names -notcontains $campaign) {
        throw "La campagne créée dans la fenêtre n'est pas enregistrée : $($names -join ', ')"
    }
    Write-Host "Campagne enregistrée : $campaign"
    Stop-Application -Process $app
    $app = $null

    Write-Step 'Second lancement'
    $app = Start-Application -Path $exe
    $names = @(Get-Json -Uri "$api/campaigns" | ForEach-Object { $_.name })
    if ($names -notcontains $campaign) {
        throw 'La campagne a disparu entre deux lancements.'
    }
    Write-Host "Campagne retrouvée : $campaign"
    Stop-Application -Process $app
    $app = $null
} finally {
    if ($app -and -not $app.HasExited) {
        $app.Kill()
    }
    $env:JDR_DATA_DIR = $previousDataDir
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $previousBrowserArguments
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
