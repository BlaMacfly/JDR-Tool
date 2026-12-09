#Requires -Version 5.1
<#
.SYNOPSIS
    Prépare, signe et publie une version de JDR Tool.

.DESCRIPTION
    À lancer sur le poste de publication (Windows), où se trouve la clé de
    signature, une fois le tag de la version poussé et le workflow « Livrables »
    terminé sur GitHub :

        git tag -a v1.2.3 -m "JDR Tool 1.2.3"
        git push origin v1.2.3
        # … attendre la fin du workflow « Livrables »
        .\scripts\publish-release.ps1 -Tag v1.2.3            # prépare et vérifie
        .\scripts\publish-release.ps1 -Tag v1.2.3 -SkipBuild -Publish

    Étapes :
      1. vérifie que le dépôt est propre et placé sur le tag ;
      2. construit l'application Windows et ses installeurs, signés (Authenticode) ;
      3. récupère les livrables Linux et Android que l'intégration continue a
         construits et essayés pour ce même commit ;
      4. signe l'APK Android ;
      5. écrit SHA256SUMS.txt et sa signature détachée SHA256SUMS.txt.p7s ;
      6. revérifie chaque signature ;
      7. avec -Publish, crée la version sur GitHub et y dépose les fichiers.

    Les notes de version sont lues dans docs/releases/<tag>.md.
    Les fichiers sont rassemblés dans target/publication/<tag>.

.EXAMPLE
    .\scripts\publish-release.ps1 -Tag v0.1.0
#>
[CmdletBinding()]
param(
    # Tag de la version, par exemple v1.2.3.
    [Parameter(Mandatory)]
    [ValidatePattern('^v\d+\.\d+\.\d+$')]
    [string]$Tag,

    # Dépôt GitHub, sous la forme propriétaire/nom.
    [string]$Repository = 'BlaMacfly/JDR-Tool',

    # Serveur d'horodatage des signatures Authenticode ; vide pour ne pas horodater.
    [string]$TimestampServer = 'http://timestamp.digicert.com',

    # Réutilise l'application Windows déjà construite (et signée) pour ce tag.
    [switch]$SkipBuild,

    # Publie la version sur GitHub. Sans cette option, rien ne quitte ce poste.
    [switch]$Publish
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

. (Join-Path $PSScriptRoot 'signing\SigningTools.ps1')

# Bibliothèque de signature d'APK du projet Android, prise sur le dépôt Maven
# de Google et contrôlée par sa somme SHA-256.
$ApksigVersion = '9.5.3'
$ApksigSha256 = '7ae2e5980c77d853e3513074ee7c822bbdcdcde1668889d17faa7fe8bc8aa821'

$repoRoot = Split-Path -Parent $PSScriptRoot
$version = $Tag.Substring(1)
$outDir = Join-Path $repoRoot "target\publication\$Tag"
$workDir = Join-Path $repoRoot "target\publication\$Tag-travail"

function Write-Step {
    param([string]$Message)
    Write-Host ''
    Write-Host "== $Message" -ForegroundColor Cyan
}

# Lance un programme externe et s'arrête s'il échoue.
function Invoke-Tool {
    param(
        [Parameter(Mandatory)][string]$Program,
        [string[]]$Arguments = @()
    )
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "« $Program $($Arguments -join ' ') » a échoué (code $LASTEXITCODE)."
    }
}

# Comme Invoke-Tool, mais renvoie la sortie du programme en un seul texte.
function Get-ToolOutput {
    param(
        [Parameter(Mandatory)][string]$Program,
        [string[]]$Arguments = @()
    )
    $output = & $Program @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "« $Program $($Arguments -join ' ') » a échoué (code $LASTEXITCODE)."
    }
    (@($output) -join "`n").Trim()
}

function Get-SingleFile {
    param(
        [Parameter(Mandatory)][string]$Directory,
        [Parameter(Mandatory)][string]$Filter
    )
    $found = @(Get-ChildItem -LiteralPath $Directory -Filter $Filter -File -ErrorAction SilentlyContinue)
    if ($found.Count -ne 1) {
        throw "Un seul fichier « $Filter » était attendu dans $Directory ; trouvé : $($found.Count)."
    }
    $found[0].FullName
}

function Find-CiFile {
    param(
        [Parameter(Mandatory)][string]$Directory,
        [Parameter(Mandatory)][string]$Name
    )
    $found = Get-ChildItem -LiteralPath $Directory -Recurse -File |
        Where-Object { $_.Name -eq $Name } |
        Select-Object -First 1
    if (-not $found) {
        throw "Fichier manquant dans les livrables de l'intégration continue : $Name"
    }
    $found.FullName
}

# 7-Zip sait ouvrir un installeur NSIS ; renvoie son chemin, ou rien s'il est absent.
function Find-SevenZip {
    $command = Get-Command 7z -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($command) {
        return $command.Source
    }
    foreach ($folder in $env:ProgramFiles, ${env:ProgramFiles(x86)}) {
        if ($folder) {
            $candidate = Join-Path $folder '7-Zip\7z.exe'
            if (Test-Path -LiteralPath $candidate) {
                return $candidate
            }
        }
    }
}

function Get-Apksig {
    $toolsDir = Join-Path $repoRoot 'target\outils'
    $jar = Join-Path $toolsDir "apksig-$ApksigVersion.jar"
    if (-not (Test-Path -LiteralPath $jar)) {
        $null = New-Item -ItemType Directory -Force -Path $toolsDir
        $url = "https://dl.google.com/dl/android/maven2/com/android/tools/build/apksig/$ApksigVersion/apksig-$ApksigVersion.jar"
        Write-Host "Téléchargement de $url"
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
        $previousProgress = $ProgressPreference
        $ProgressPreference = 'SilentlyContinue'
        try {
            Invoke-WebRequest -Uri $url -OutFile "$jar.partiel" -UseBasicParsing
        } finally {
            $ProgressPreference = $previousProgress
        }
        Move-Item -LiteralPath "$jar.partiel" -Destination $jar
    }
    $hash = (Get-FileHash -LiteralPath $jar -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($hash -ne $ApksigSha256) {
        Remove-Item -LiteralPath $jar
        throw "apksig-$ApksigVersion.jar : somme de contrôle inattendue ($hash). Fichier supprimé."
    }
    $jar
}

Push-Location $repoRoot
try {
    # ------------------------------------------------------------------ 1
    Write-Step 'Vérifications'

    foreach ($tool in 'git', 'gh', 'cargo', 'trunk', 'npm.cmd', 'npx.cmd', 'java') {
        if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) {
            throw "Outil introuvable : $tool"
        }
    }

    $notesPath = Join-Path $repoRoot "docs\releases\$Tag.md"
    if (-not (Test-Path -LiteralPath $notesPath)) {
        throw "Notes de version introuvables : $notesPath"
    }

    $cargoToml = Get-Content -Raw -LiteralPath (Join-Path $repoRoot 'Cargo.toml')
    $cargoVersion = [regex]::Match($cargoToml, '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
    if ($cargoVersion -ne $version) {
        throw "Cargo.toml annonce la version « $cargoVersion », le tag demande « $version »."
    }

    if (Get-ToolOutput git @('status', '--porcelain')) {
        throw 'Le dépôt contient des modifications non enregistrées.'
    }
    $head = Get-ToolOutput git @('rev-parse', 'HEAD')
    $tagCommit = Get-ToolOutput git @('rev-parse', "$Tag^{commit}")
    if ($head -ne $tagCommit) {
        throw "Le dépôt n'est pas placé sur le tag $Tag (git checkout $Tag)."
    }
    if (-not (Get-ToolOutput git @('ls-remote', '--tags', 'origin', "refs/tags/$Tag"))) {
        throw "Le tag $Tag n'a pas été poussé sur GitHub."
    }

    $certificate = Get-SigningCertificate
    $timestamped = [bool]$TimestampServer
    Write-Host "Version      : $version (commit $head)"
    Write-Host "Signataire   : $($certificate.Subject)"
    Write-Host "Empreinte    : $($certificate.Thumbprint)"

    if (Test-Path -LiteralPath $outDir) { Remove-Item -LiteralPath $outDir -Recurse -Force }
    if (Test-Path -LiteralPath $workDir) { Remove-Item -LiteralPath $workDir -Recurse -Force }
    $null = New-Item -ItemType Directory -Force -Path $outDir, $workDir

    # ------------------------------------------------------------------ 2
    $bundleDir = Join-Path $repoRoot 'target\release\bundle'
    if ($SkipBuild) {
        Write-Step 'Application Windows : fichiers déjà construits'
    } else {
        Write-Step 'Interface web'
        Push-Location (Join-Path $repoRoot 'apps\frontend')
        try {
            Invoke-Tool trunk @('build', '--release')
        } finally {
            Pop-Location
        }

        Write-Step 'Serveur autonome'
        Invoke-Tool cargo @('build', '--release', '--locked', '-p', 'jdr-server')

        Write-Step 'Application Windows et installeurs'
        # Les installeurs d'une construction précédente ne doivent pas être pris
        # pour ceux de cette version.
        if (Test-Path -LiteralPath $bundleDir) { Remove-Item -LiteralPath $bundleDir -Recurse -Force }

        # Tauri signe l'exécutable, le désinstalleur et les installeurs avec
        # signtool, en désignant la clé par l'empreinte de son certificat.
        $signing = @{
            certificateThumbprint = $certificate.Thumbprint
            digestAlgorithm       = 'sha256'
        }
        if ($timestamped) {
            $signing.timestampUrl = $TimestampServer
            $signing.tsp = $true
        }
        $overridePath = Join-Path $workDir 'tauri-signature.json'
        $overrideJson = @{ bundle = @{ windows = $signing } } | ConvertTo-Json -Depth 5
        [System.IO.File]::WriteAllText($overridePath, $overrideJson, [System.Text.UTF8Encoding]::new($false))

        Push-Location (Join-Path $repoRoot 'apps\native')
        try {
            Invoke-Tool npm.cmd @('ci')
            Invoke-Tool npx.cmd @('tauri', 'build', '--config', $overridePath)
        } finally {
            Pop-Location
        }
    }

    Write-Step 'Fichiers Windows'
    $setup = Get-SingleFile -Directory (Join-Path $bundleDir 'nsis') -Filter "*_${version}_x64-setup.exe"
    $msi = Get-SingleFile -Directory (Join-Path $bundleDir 'msi') -Filter "*_${version}_x64_*.msi"
    foreach ($file in $setup, $msi) {
        Assert-AuthenticodeSignature -Path $file -Certificate $certificate -RequireTimestamp:$timestamped
        Write-Host "Signature vérifiée : $file"
    }

    # L'exécutable laissé dans target/release n'est pas signé : Tauri signe la
    # copie qu'il range dans chaque installeur. C'est donc le contenu des
    # installeurs que l'on contrôle, sans rien installer.
    $msiContent = Join-Path $workDir 'contenu-msi'
    $extraction = Start-Process -FilePath msiexec.exe -PassThru `
        -ArgumentList '/a', "`"$msi`"", '/qn', "TARGETDIR=`"$msiContent`""
    if (-not $extraction.WaitForExit(120000)) {
        $extraction.Kill()
        throw "L'extraction du MSI ne se termine pas."
    }
    if ($extraction.ExitCode -ne 0) {
        throw "Le MSI n'a pas pu être extrait (code $($extraction.ExitCode))."
    }
    $packaged = Get-SingleFile -Directory (Join-Path $msiContent 'PFiles\JDR Tool') -Filter 'jdr-tool.exe'
    Assert-AuthenticodeSignature -Path $packaged -Certificate $certificate -RequireTimestamp:$timestamped
    Write-Host 'Signature vérifiée : jdr-tool.exe contenu dans le MSI'

    $sevenZip = Find-SevenZip
    if ($sevenZip) {
        $setupContent = Join-Path $workDir 'contenu-installeur'
        & $sevenZip x $setup "-o$setupContent" -y | Out-Null
        if ($LASTEXITCODE -ne 0) {
            throw "L'installeur n'a pas pu être extrait par 7-Zip (code $LASTEXITCODE)."
        }
        foreach ($name in 'jdr-tool.exe', 'uninstall.exe') {
            Assert-AuthenticodeSignature -Path (Join-Path $setupContent $name) -Certificate $certificate -RequireTimestamp:$timestamped
            Write-Host "Signature vérifiée : $name contenu dans l'installeur"
        }
    } else {
        Write-Warning "7-Zip est introuvable : le contenu de l'installeur .exe n'a pas été contrôlé."
    }

    Copy-Item -LiteralPath $setup -Destination (Join-Path $outDir "JDR-Tool_${version}_windows_x64-setup.exe")
    Copy-Item -LiteralPath $msi -Destination (Join-Path $outDir "JDR-Tool_${version}_windows_x64.msi")

    # Le serveur autonome : signé sur une copie, puis archivé.
    $server = Join-Path $workDir 'jdr-server.exe'
    Copy-Item -LiteralPath (Join-Path $repoRoot 'target\release\jdr-server.exe') -Destination $server
    Set-ReleaseSignature -Path $server -Certificate $certificate -TimestampServer $TimestampServer
    Write-Host "Signé : $server"
    Compress-Archive -LiteralPath $server -DestinationPath (Join-Path $outDir "jdr-server_${version}_windows_x64.zip")

    # ------------------------------------------------------------------ 3
    Write-Step 'Livrables Linux et Android construits par l''intégration continue'
    $runsJson = Get-ToolOutput gh @(
        'run', 'list', '--repo', $Repository, '--workflow', 'build.yml', '--commit', $head,
        '--json', 'databaseId,status,conclusion,createdAt'
    )
    $runs = ConvertFrom-Json -InputObject $runsJson
    $run = $runs |
        Where-Object { $_.status -eq 'completed' -and $_.conclusion -eq 'success' } |
        Sort-Object createdAt -Descending |
        Select-Object -First 1
    if (-not $run) {
        throw "Aucune exécution réussie du workflow « Livrables » pour le commit $head. Attendez sa fin, ou corrigez-le."
    }
    Write-Host "Exécution $($run.databaseId) du workflow « Livrables »"
    $ciDir = Join-Path $workDir 'ci'
    Invoke-Tool gh @(
        'run', 'download', "$($run.databaseId)", '--repo', $Repository,
        '--name', 'linux', '--name', 'android', '--dir', $ciDir
    )
    $linuxFiles = @(
        "JDR-Tool_${version}_linux_amd64.deb",
        "JDR-Tool_${version}_linux_x86_64.rpm",
        "JDR-Tool_${version}_linux_x86_64.AppImage",
        "jdr-server_${version}_linux_x86_64.tar.gz"
    )
    foreach ($name in $linuxFiles) {
        Copy-Item -LiteralPath (Find-CiFile -Directory $ciDir -Name $name) -Destination (Join-Path $outDir $name)
    }

    # ------------------------------------------------------------------ 4
    Write-Step 'Signature de l''APK Android'
    $unsignedApk = Find-CiFile -Directory $ciDir -Name "JDR-Tool_${version}_android_non-signe.apk"
    $signedApk = Join-Path $outDir "JDR-Tool_${version}_android.apk"
    Invoke-Tool java @(
        '-cp', (Get-Apksig), (Join-Path $PSScriptRoot 'signing\SignApk.java'),
        (Get-PublishedCertificatePath), $unsignedApk, $signedApk
    )

    # ------------------------------------------------------------------ 5
    Write-Step 'Sommes de contrôle signées'
    $files = Get-ChildItem -LiteralPath $outDir -File | Sort-Object Name
    $lines = foreach ($file in $files) {
        $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $($file.Name)"
    }
    $sumsPath = Join-Path $outDir 'SHA256SUMS.txt'
    $signaturePath = "$sumsPath.p7s"
    [System.IO.File]::WriteAllText($sumsPath, (($lines -join "`n") + "`n"), [System.Text.UTF8Encoding]::new($false))
    New-DetachedSignature -ContentPath $sumsPath -SignaturePath $signaturePath -Certificate $certificate

    # ------------------------------------------------------------------ 6
    Write-Step 'Vérification finale'
    Assert-DetachedSignature -ContentPath $sumsPath -SignaturePath $signaturePath -Certificate $certificate
    foreach ($name in "JDR-Tool_${version}_windows_x64-setup.exe", "JDR-Tool_${version}_windows_x64.msi") {
        Assert-AuthenticodeSignature -Path (Join-Path $outDir $name) -Certificate $certificate -RequireTimestamp:$timestamped
    }
    Get-ChildItem -LiteralPath $outDir -File |
        Sort-Object Name |
        Format-Table -AutoSize Name, @{ Label = 'Taille (octets)'; Expression = { $_.Length }; Alignment = 'Right' } |
        Out-String |
        Write-Host
    Write-Host "Fichiers prêts : $outDir"

    # ------------------------------------------------------------------ 7
    if ($Publish) {
        Write-Step "Publication de $Tag sur GitHub"
        $assets = @(Get-ChildItem -LiteralPath $outDir -File | Sort-Object Name | ForEach-Object { $_.FullName })
        Invoke-Tool gh (@(
                'release', 'create', $Tag, '--repo', $Repository, '--verify-tag',
                '--title', "JDR Tool $version", '--notes-file', $notesPath
            ) + $assets)
    } else {
        Write-Host ''
        Write-Host 'Rien n''a été publié. Pour publier ces fichiers :'
        Write-Host "  .\scripts\publish-release.ps1 -Tag $Tag -SkipBuild -Publish"
    }
} finally {
    Pop-Location
}
