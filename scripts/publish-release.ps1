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
        .\scripts\publish-release.ps1 -Tag v1.2.3 -Publish   # publie ce qui a été préparé

    Sans -Publish, le script prépare les fichiers et rien ne quitte ce poste :
      1. vérifie que le dépôt est propre et placé sur le tag ;
      2. construit l'application Windows et ses installeurs, signés (Authenticode) ;
      3. récupère les livrables Linux et Android que l'intégration continue a
         construits et essayés pour ce même commit ;
      4. signe l'APK Android ;
      5. écrit SHA256SUMS.txt et sa signature détachée SHA256SUMS.txt.p7s ;
      6. revérifie le tout.

    Avec -Publish, rien n'est reconstruit ni signé de nouveau : les fichiers
    préparés sont revérifiés, déposés sur GitHub dans un brouillon de version et
    comparés à ce que GitHub a reçu. Le workflow « Vérification d'une version »
    reprend alors ce brouillon — signatures, sommes de contrôle, installation de
    l'APK signé sur un émulateur — et la version n'est rendue publique que s'il
    réussit.

    Avant de poser le tag, -Rehearsal fait une répétition générale à partir du
    commit courant, sans tag ; il faut que le workflow « Livrables » ait réussi
    pour ce commit (lancé à la demande) :

        .\scripts\publish-release.ps1 -Rehearsal            # la même préparation
        .\scripts\publish-release.ps1 -Rehearsal -Publish   # le même dépôt, à blanc

    La répétition du dépôt place les fichiers dans un brouillon que personne
    d'autre ne voit, le fait vérifier par le même workflow, puis le supprime.
    Une répétition ne crée aucun tag et ne publie jamais rien.

    Les notes de version sont lues dans docs/releases/<tag>.md.
    Les fichiers sont rassemblés dans target/publication/<tag>.

.EXAMPLE
    .\scripts\publish-release.ps1 -Rehearsal

.EXAMPLE
    .\scripts\publish-release.ps1 -Tag v0.1.0
#>
[CmdletBinding(DefaultParameterSetName = 'Version')]
param(
    # Tag de la version, par exemple v1.2.3.
    [Parameter(Mandatory, ParameterSetName = 'Version')]
    [ValidatePattern('^v\d+\.\d+\.\d+$')]
    [string]$Tag,

    # Répétition générale sur le commit courant, sans tag : rien n'est publiable.
    [Parameter(Mandatory, ParameterSetName = 'Repetition')]
    [switch]$Rehearsal,

    # Dépôt GitHub, sous la forme propriétaire/nom.
    [string]$Repository = 'BlaMacfly/JDR-Tool',

    # Serveur d'horodatage des signatures Authenticode ; vide pour ne pas horodater.
    [string]$TimestampServer = 'http://timestamp.digicert.com',

    # Préparation : réutilise l'application Windows déjà construite pour ce commit.
    [switch]$SkipBuild,

    # Publie sur GitHub les fichiers déjà préparés pour ce tag. Avec -Rehearsal,
    # dépose ceux de la répétition dans un brouillon, vérifié puis supprimé.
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
$cargoToml = Get-Content -Raw -LiteralPath (Join-Path $repoRoot 'Cargo.toml')
$cargoVersion = [regex]::Match($cargoToml, '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
if ($Rehearsal) {
    $version = $cargoVersion
    $label = "repetition-$version"
} else {
    $version = $Tag.Substring(1)
    $label = $Tag
}
$outDir = Join-Path $repoRoot "target\publication\$label"
$workDir = Join-Path $repoRoot "target\publication\$label-travail"
# Le commit pour lequel les fichiers de $outDir ont été préparés.
$commitPath = Join-Path $workDir 'commit.txt'

# Les fichiers d'une version, toutes plateformes confondues. Une version n'est
# ni préparée ni publiée s'il en manque un.
$linuxFiles = @(
    "JDR-Tool_${version}_linux_amd64.deb",
    "JDR-Tool_${version}_linux_x86_64.rpm",
    "JDR-Tool_${version}_linux_x86_64.AppImage",
    "jdr-server_${version}_linux_x86_64.tar.gz"
)
$deliverables = @(
    "JDR-Tool_${version}_windows_x64-setup.exe",
    "JDR-Tool_${version}_windows_x64.msi",
    "jdr-server_${version}_windows_x64.zip",
    "JDR-Tool_${version}_android.apk"
) + $linuxFiles
$sumsName = 'SHA256SUMS.txt'
$sumsSignatureName = 'SHA256SUMS.txt.p7s'

function Write-Step {
    param([string]$Message)
    Write-Host ''
    Write-Host "== $Message" -ForegroundColor Cyan
}

# Lance un programme externe tel quel ; seul son code de retour dit s'il a
# réussi. Dès que la sortie d'erreur du script est redirigée (« 2>&1 »),
# Windows PowerShell change en erreur chaque ligne qu'un programme y écrit — la
# progression de cargo, par exemple — et, sans cette précaution, arrêterait le
# script en plein travail.
function Invoke-Native {
    param(
        [Parameter(Mandatory)][string]$Program,
        [string[]]$Arguments = @()
    )
    $ErrorActionPreference = 'Continue'
    & $Program @Arguments
}

# Lance un programme externe et s'arrête s'il échoue.
function Invoke-Tool {
    param(
        [Parameter(Mandatory)][string]$Program,
        [string[]]$Arguments = @()
    )
    Invoke-Native $Program $Arguments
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
    $output = Invoke-Native $Program $Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "« $Program $($Arguments -join ' ') » a échoué (code $LASTEXITCODE)."
    }
    (@($output) -join "`n").Trim()
}

function Get-Sha256 {
    param([Parameter(Mandatory)][string]$Path)
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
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
    $hash = Get-Sha256 -Path $jar
    if ($hash -ne $ApksigSha256) {
        Remove-Item -LiteralPath $jar
        throw "apksig-$ApksigVersion.jar : somme de contrôle inattendue ($hash). Fichier supprimé."
    }
    $jar
}

# Vérifie le dossier des fichiers préparés : tous les fichiers de la version
# sont là et rien d'autre, la liste des sommes de contrôle est signée par la
# clé attendue et correspond aux fichiers, les installeurs Windows sont signés.
# Renvoie la table « nom du fichier → somme SHA-256 ».
function Assert-PreparedFiles {
    param(
        [Parameter(Mandatory)]
        [System.Security.Cryptography.X509Certificates.X509Certificate2]$Certificate,
        [switch]$RequireTimestamp
    )
    $sumsPath = Join-Path $outDir $sumsName
    $signaturePath = Join-Path $outDir $sumsSignatureName
    foreach ($path in $sumsPath, $signaturePath) {
        if (-not (Test-Path -LiteralPath $path)) {
            throw "Fichier manquant : $path"
        }
    }
    Assert-DetachedSignature -ContentPath $sumsPath -SignaturePath $signaturePath -Certificate $Certificate

    $listed = @{}
    foreach ($line in [System.IO.File]::ReadAllLines($sumsPath)) {
        if ($line -notmatch '^([0-9a-f]{64})  (\S+)$') {
            throw "Ligne inattendue dans ${sumsName} : $line"
        }
        $listed[$Matches[2]] = $Matches[1]
    }

    $present = @(Get-ChildItem -LiteralPath $outDir -File |
            Where-Object { $_.Name -ne $sumsName -and $_.Name -ne $sumsSignatureName } |
            ForEach-Object { $_.Name })
    $problems = @(
        $deliverables | Where-Object { $present -notcontains $_ } | ForEach-Object { "manquant : $_" }
        $present | Where-Object { $deliverables -notcontains $_ } | ForEach-Object { "en trop : $_" }
    )
    if ($problems.Count -gt 0) {
        throw "Le dossier $outDir ne contient pas exactement les fichiers de la version ($($problems -join ' ; '))."
    }
    foreach ($name in $deliverables) {
        if (-not $listed.ContainsKey($name)) {
            throw "$name est absent de $sumsName."
        }
        if ((Get-Sha256 -Path (Join-Path $outDir $name)) -ne $listed[$name]) {
            throw "$name ne correspond plus à sa somme de contrôle dans $sumsName."
        }
    }
    if ($listed.Count -ne $deliverables.Count) {
        throw "$sumsName cite $($listed.Count) fichiers ; $($deliverables.Count) étaient attendus."
    }

    foreach ($name in $deliverables | Where-Object { $_ -like '*.exe' -or $_ -like '*.msi' }) {
        Assert-AuthenticodeSignature -Path (Join-Path $outDir $name) -Certificate $Certificate -RequireTimestamp:$RequireTimestamp
    }
    $listed
}

# Essaie le serveur autonome : il démarre, sert l'interface web et l'API,
# enregistre une campagne et la retrouve après avoir été arrêté puis relancé.
function Assert-ServerWorks {
    param([Parameter(Mandatory)][string]$Path)

    $address = '127.0.0.1:17979'
    $base = "http://$address"
    $campaign = 'Campagne du serveur autonome'
    $data = Join-Path $workDir 'essai-serveur'
    $null = New-Item -ItemType Directory -Force -Path $data

    function Start-Server {
        $process = Start-Process -FilePath $Path -PassThru -WindowStyle Hidden `
            -ArgumentList '--bind', $address, '--data-dir', "`"$data`"", '--local-gm-login', 'true'
        foreach ($attempt in 1..40) {
            try {
                $null = Invoke-RestMethod -Uri "$base/api/health" -TimeoutSec 2
                return $process
            } catch {
                if ($process.HasExited) {
                    throw "Le serveur s'est arrêté avant d'être prêt (code $($process.ExitCode))."
                }
                Start-Sleep -Milliseconds 500
            }
        }
        $process.Kill()
        throw 'Le serveur ne répond pas.'
    }

    function Stop-Server {
        param($Process)
        if (-not $Process.HasExited) {
            $Process.Kill()
            $Process.WaitForExit()
        }
    }

    $process = Start-Server
    try {
        $health = Invoke-RestMethod -Uri "$base/api/health"
        if ($health.version -ne $version) {
            throw "Le serveur annonce la version « $($health.version) » au lieu de « $version »."
        }
        $page = (Invoke-WebRequest -Uri "$base/" -UseBasicParsing).Content
        if ($page -notmatch '<title>JDR Tool</title>') {
            throw "Le serveur ne sert pas la page d'accueil de l'interface."
        }
        # La page charge l'interface compilée en WebAssembly : le fichier doit être servi.
        if ($page -notmatch '/[A-Za-z0-9_.-]+_bg\.wasm') {
            throw "La page d'accueil ne référence aucun fichier WebAssembly."
        }
        $wasm = Invoke-WebRequest -Uri "$base$($Matches[0])" -UseBasicParsing
        if ($wasm.RawContentLength -lt 100000) {
            throw "Le fichier WebAssembly servi est anormalement petit ($($wasm.RawContentLength) octets)."
        }
        # Sur la machine du serveur, la session du MJ s'ouvre sans mot de passe.
        $null = Invoke-WebRequest -Uri "$base/api/auth/gm/local" -Method Post -ContentType 'application/json' `
            -Body '{}' -UseBasicParsing -SessionVariable 'gm'
        $body = [System.Text.Encoding]::UTF8.GetBytes((@{ name = $campaign } | ConvertTo-Json))
        $null = Invoke-RestMethod -Uri "$base/api/campaigns" -Method Post -ContentType 'application/json' `
            -Body $body -WebSession $gm
    } finally {
        Stop-Server $process
    }

    $process = Start-Server
    try {
        $campaigns = Invoke-RestMethod -Uri "$base/api/campaigns" -WebSession $gm
        $names = @($campaigns | ForEach-Object { $_.name })
        if ($names -notcontains $campaign) {
            throw 'La campagne enregistrée a disparu après le redémarrage du serveur.'
        }
    } finally {
        Stop-Server $process
    }
}

# La version de ce tag sur GitHub, brouillon compris, ou rien si elle n'existe pas.
function Get-GitHubRelease {
    # Un brouillon n'apparaît que dans la liste des versions.
    $json = Get-ToolOutput gh @('api', "repos/$Repository/releases?per_page=100")
    $releases = ConvertFrom-Json -InputObject $json
    @($releases) | Where-Object { $_ -and $_.tag_name -eq $label } | Select-Object -First 1
}

# Numéro de la dernière exécution d'un workflow, ou 0 s'il n'a jamais tourné.
function Get-LatestRunId {
    param([Parameter(Mandatory)][string]$Workflow)
    $json = Get-ToolOutput gh @(
        'run', 'list', '--repo', $Repository, '--workflow', $Workflow, '--limit', '1', '--json', 'databaseId'
    )
    $runs = ConvertFrom-Json -InputObject $json
    $latest = @($runs) | Where-Object { $_ } | Select-Object -First 1
    if ($latest) { [long]$latest.databaseId } else { [long]0 }
}

if ($Publish -and $SkipBuild) {
    throw '-SkipBuild sert à la préparation ; -Publish publie les fichiers déjà préparés, sans rien reconstruire.'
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

    $notesPath = Join-Path $repoRoot "docs\releases\v$version.md"
    if (-not (Test-Path -LiteralPath $notesPath)) {
        throw "Notes de version introuvables : $notesPath"
    }

    if ($cargoVersion -ne $version) {
        throw "Cargo.toml annonce la version « $cargoVersion », le tag demande « $version »."
    }

    if (Get-ToolOutput git @('status', '--porcelain')) {
        throw 'Le dépôt contient des modifications non enregistrées.'
    }
    $head = Get-ToolOutput git @('rev-parse', 'HEAD')
    if ($Rehearsal) {
        Write-Host 'Répétition générale : le commit courant est préparé comme une version, sans tag.'
    } else {
        $tagCommit = Get-ToolOutput git @('rev-parse', "$Tag^{commit}")
        if ($head -ne $tagCommit) {
            throw "Le dépôt n'est pas placé sur le tag $Tag (git checkout $Tag)."
        }
        if (-not (Get-ToolOutput git @('ls-remote', '--tags', 'origin', "refs/tags/$Tag"))) {
            throw "Le tag $Tag n'a pas été poussé sur GitHub."
        }
    }

    $certificate = Get-SigningCertificate
    $timestamped = [bool]$TimestampServer
    Write-Host "Version      : $version (commit $head)"
    Write-Host "Empreinte    : $($certificate.Thumbprint)"

    if ($Publish) {
        # -------------------------------------------------------------- 7
        Write-Step 'Fichiers préparés'
        if (-not (Test-Path -LiteralPath (Join-Path $outDir $sumsName))) {
            throw "Aucun fichier préparé dans $outDir : lancez d'abord ce script sans -Publish."
        }
        $sums = Assert-PreparedFiles -Certificate $certificate -RequireTimestamp:$timestamped
        Write-Host "Vérifiés : $($sums.Count) fichiers et leur liste signée, dans $outDir"
        $preparedCommit = ''
        if (Test-Path -LiteralPath $commitPath) {
            $preparedCommit = [System.IO.File]::ReadAllText($commitPath).Trim()
        }
        if ($preparedCommit -ne $head) {
            throw "Ces fichiers ont été préparés pour le commit « $preparedCommit », pas pour $head : relancez la préparation."
        }

        Write-Step "Dépôt de $label sur GitHub, en brouillon"
        $existing = Get-GitHubRelease
        if ($existing) {
            if (-not $existing.draft) {
                throw "La version $label est déjà publiée : une version publiée n'est jamais remplacée."
            }
            Write-Host 'Un brouillon du même nom existait déjà : il est remplacé.'
            Invoke-Tool gh @('release', 'delete', $label, '--repo', $Repository, '--yes')
        }
        $names = $deliverables + $sumsName + $sumsSignatureName
        $assets = @($names | ForEach-Object { Join-Path $outDir $_ })
        if ($Rehearsal) {
            # Un brouillon dont le tag n'existe pas : GitHub ne crée ce tag qu'à
            # la publication, qui n'a jamais lieu pour une répétition.
            $create = @('--target', $head, '--title', "JDR Tool $version — répétition, à ne pas publier")
        } else {
            $create = @('--verify-tag', '--title', "JDR Tool $version")
        }
        try {
            Invoke-Tool gh (@(
                    'release', 'create', $label, '--repo', $Repository, '--draft', '--notes-file', $notesPath
                ) + $create + $assets)

            Write-Step 'Contrôle des fichiers reçus par GitHub'
            $release = Get-GitHubRelease
            if (-not $release) {
                throw "Le brouillon $label est introuvable sur GitHub."
            }
            $received = @($release.assets)
            if ($received.Count -ne $names.Count) {
                throw "GitHub a reçu $($received.Count) fichiers ; $($names.Count) étaient attendus."
            }
            foreach ($name in $names) {
                $asset = $received | Where-Object { $_.name -eq $name } | Select-Object -First 1
                if (-not $asset) {
                    throw "GitHub n'a pas reçu $name."
                }
                $local = Get-Sha256 -Path (Join-Path $outDir $name)
                $digest = $asset.PSObject.Properties['digest']
                if (-not $digest -or -not $digest.Value) {
                    throw "GitHub n'indique pas la somme de contrôle de $name : contrôle impossible."
                }
                if ($digest.Value -ne "sha256:$local") {
                    throw "$name : GitHub a reçu un fichier différent ($($digest.Value))."
                }
                Write-Host "Identique : $name"
            }

            Write-Step 'Essai des fichiers déposés'
            # Le workflow reprend le brouillon tel que GitHub le servira. Il est lancé
            # sur la branche principale : un outil de contrôle, pas une partie de la
            # version, que l'on peut donc corriger sans toucher au tag.
            $workflow = 'verify-release.yml'
            $previousRun = Get-LatestRunId -Workflow $workflow
            Invoke-Tool gh @('workflow', 'run', $workflow, '--repo', $Repository, '-f', "tag=$label")
            $verification = [long]0
            foreach ($attempt in 1..24) {
                Start-Sleep -Seconds 5
                $latestRun = Get-LatestRunId -Workflow $workflow
                if ($latestRun -gt $previousRun) {
                    $verification = $latestRun
                    break
                }
            }
            if ($verification -eq 0) {
                throw "Le workflow « $workflow » a été lancé, mais son exécution est introuvable. Rien n'a été publié."
            }
            $verificationUrl = "https://github.com/$Repository/actions/runs/$verification"
            Write-Host "Exécution $verification : $verificationUrl"
            Invoke-Native gh @('run', 'watch', "$verification", '--repo', $Repository, '--interval', '30', '--exit-status')
            if ($LASTEXITCODE -ne 0) {
                throw "La vérification des fichiers déposés a échoué ($verificationUrl). Rien n'a été publié."
            }
        } finally {
            # Réussie ou non, une répétition ne laisse rien derrière elle : ni
            # après l'essai, ni après un dépôt ou un contrôle qui échoue.
            if ($Rehearsal -and (Get-GitHubRelease)) {
                Invoke-Tool gh @('release', 'delete', $label, '--repo', $Repository, '--yes')
                Write-Host "Brouillon $label supprimé."
            }
        }
        if ($Rehearsal) {
            Write-Host ''
            Write-Host 'Répétition du dépôt réussie : fichiers déposés, comparés, vérifiés, puis retirés.'
            Write-Host 'Rien n''a été publié et aucun tag n''a été créé.'
            return
        }

        Write-Step "Publication de $Tag"
        Invoke-Tool gh @('release', 'edit', $Tag, '--repo', $Repository, '--draft=false')
        Write-Host "Version publiée : https://github.com/$Repository/releases/tag/$Tag"
        return
    }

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
        Invoke-Native $sevenZip @('x', $setup, "-o$setupContent", '-y') | Out-Null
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
    $serverZip = Join-Path $outDir "jdr-server_${version}_windows_x64.zip"
    Compress-Archive -LiteralPath $server -DestinationPath $serverZip

    # L'essai porte sur l'archive telle qu'elle sera téléchargée.
    $serverContent = Join-Path $workDir 'contenu-zip'
    Expand-Archive -LiteralPath $serverZip -DestinationPath $serverContent
    $delivered = Get-SingleFile -Directory $serverContent -Filter 'jdr-server.exe'
    Assert-AuthenticodeSignature -Path $delivered -Certificate $certificate -RequireTimestamp:$timestamped
    Assert-ServerWorks -Path $delivered
    Write-Host 'Essayé : le serveur de l''archive démarre, sert l''interface et l''API, et conserve ses données'

    # ------------------------------------------------------------------ 3
    Write-Step 'Livrables Linux et Android construits par l''intégration continue'
    $runsJson = Get-ToolOutput gh @(
        'run', 'list', '--repo', $Repository, '--workflow', 'build.yml', '--commit', $head,
        '--json', 'databaseId,status,conclusion,createdAt'
    )
    $runs = ConvertFrom-Json -InputObject $runsJson
    $run = @($runs) |
        Where-Object { $_ -and $_.status -eq 'completed' -and $_.conclusion -eq 'success' } |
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
    $lines = foreach ($name in $deliverables | Sort-Object) {
        $path = Join-Path $outDir $name
        if (-not (Test-Path -LiteralPath $path)) {
            throw "Fichier manquant : $path"
        }
        "$(Get-Sha256 -Path $path)  $name"
    }
    $sumsPath = Join-Path $outDir $sumsName
    [System.IO.File]::WriteAllText($sumsPath, (($lines -join "`n") + "`n"), [System.Text.UTF8Encoding]::new($false))
    New-DetachedSignature -ContentPath $sumsPath -SignaturePath (Join-Path $outDir $sumsSignatureName) -Certificate $certificate

    # ------------------------------------------------------------------ 6
    Write-Step 'Vérification finale'
    $null = Assert-PreparedFiles -Certificate $certificate -RequireTimestamp:$timestamped
    [System.IO.File]::WriteAllText($commitPath, "$head`n", [System.Text.UTF8Encoding]::new($false))
    Get-ChildItem -LiteralPath $outDir -File |
        Sort-Object Name |
        Format-Table -AutoSize Name, @{ Label = 'Taille (octets)'; Expression = { $_.Length }; Alignment = 'Right' } |
        Out-String |
        Write-Host
    Write-Host "Fichiers prêts : $outDir"
    Write-Host ''
    if ($Rehearsal) {
        Write-Host 'Répétition de la préparation réussie. Pour répéter aussi le dépôt sur GitHub'
        Write-Host '(brouillon que personne d''autre ne voit, vérifié puis supprimé) :'
        Write-Host '  .\scripts\publish-release.ps1 -Rehearsal -Publish'
        Write-Host ''
        Write-Host 'Ces fichiers ne sont pas ceux d''une version. Pour la vraie : posez le tag,'
        Write-Host 'attendez la fin du workflow « Livrables », puis préparez la version :'
        Write-Host "  .\scripts\publish-release.ps1 -Tag v$version"
    } else {
        Write-Host 'Rien n''a été publié. Pour publier ces fichiers tels quels :'
        Write-Host "  .\scripts\publish-release.ps1 -Tag $Tag -Publish"
    }
} finally {
    Pop-Location
}
