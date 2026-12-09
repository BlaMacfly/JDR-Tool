# Fonctions communes aux scripts de signature de JDR Tool.
#
# À charger par :  . "$PSScriptRoot\SigningTools.ps1"
#
# Le certificat public publié dans docs/signing désigne la clé à utiliser : les
# scripts retrouvent la clé privée correspondante dans le magasin de certificats
# de l'utilisateur Windows. La clé privée ne quitte jamais ce magasin.

Set-StrictMode -Version Latest

Add-Type -AssemblyName System.Security

$script:SigningPublicCertPath = Join-Path (Split-Path -Parent (Split-Path -Parent $PSScriptRoot)) 'docs\signing\jdr-tool-signing.cer'

# Identifiant de l'algorithme SHA-256.
$script:Sha256Oid = '2.16.840.1.101.3.4.2.1'

function Get-PublishedCertificatePath {
    $script:SigningPublicCertPath
}

# Certificat public publié avec le dépôt.
function Get-PublishedCertificate {
    $path = $script:SigningPublicCertPath
    if (-not (Test-Path -LiteralPath $path)) {
        throw "Certificat public introuvable : $path`nCréez la clé de signature avec scripts\signing\New-SigningCertificate.ps1."
    }
    [System.Security.Cryptography.X509Certificates.X509Certificate2]::new($path)
}

# Certificat du magasin de l'utilisateur, avec sa clé privée, correspondant au
# certificat publié.
function Get-SigningCertificate {
    $published = Get-PublishedCertificate
    $found = Get-ChildItem -LiteralPath 'Cert:\CurrentUser\My' |
        Where-Object { $_.Thumbprint -eq $published.Thumbprint } |
        Select-Object -First 1
    if (-not $found) {
        throw "La clé de signature (empreinte $($published.Thumbprint)) est absente du magasin de certificats de cet utilisateur. Restaurez-la depuis sa sauvegarde."
    }
    if (-not $found.HasPrivateKey) {
        throw "Le certificat $($published.Thumbprint) est présent, mais sans sa clé privée : impossible de signer."
    }
    $found
}

# Empreinte SHA-256 d'un certificat, sous la forme AA:BB:CC…
function Get-CertificateSha256 {
    param(
        [Parameter(Mandatory)]
        [System.Security.Cryptography.X509Certificates.X509Certificate2]$Certificate
    )
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        ($sha.ComputeHash($Certificate.RawData) | ForEach-Object { $_.ToString('X2') }) -join ':'
    } finally {
        $sha.Dispose()
    }
}

# Écrit la partie publique d'un certificat, au format PEM.
function Export-PublicCertificate {
    param(
        [Parameter(Mandatory)]
        [System.Security.Cryptography.X509Certificates.X509Certificate2]$Certificate,
        [Parameter(Mandatory)]
        [string]$Path
    )
    $base64 = [Convert]::ToBase64String($Certificate.RawData)
    $lines = for ($i = 0; $i -lt $base64.Length; $i += 64) {
        $base64.Substring($i, [Math]::Min(64, $base64.Length - $i))
    }
    $pem = (@('-----BEGIN CERTIFICATE-----') + $lines + @('-----END CERTIFICATE-----')) -join "`n"
    [System.IO.File]::WriteAllText($Path, $pem + "`n", [System.Text.ASCIIEncoding]::new())
}

# Vérifie qu'un fichier porte une signature Authenticode intacte, faite avec le
# certificat attendu.
#
# Le certificat est auto-signé : Windows ne le rattache à aucune autorité de
# confiance et annonce donc « UnknownError » (racine non approuvée) plutôt que
# « Valid ». Un fichier modifié après signature donne « HashMismatch ».
function Assert-AuthenticodeSignature {
    param(
        [Parameter(Mandatory)]
        [string]$Path,
        [Parameter(Mandatory)]
        [System.Security.Cryptography.X509Certificates.X509Certificate2]$Certificate,
        [switch]$RequireTimestamp
    )
    $signature = Get-AuthenticodeSignature -LiteralPath $Path
    if ($signature.Status -notin @('Valid', 'UnknownError')) {
        throw "Signature absente ou invalide ($($signature.Status)) : $Path"
    }
    if (-not $signature.SignerCertificate -or $signature.SignerCertificate.Thumbprint -ne $Certificate.Thumbprint) {
        throw "Le fichier n'est pas signé avec le certificat attendu : $Path"
    }
    if ($RequireTimestamp -and -not $signature.TimeStamperCertificate) {
        throw "La signature n'est pas horodatée : $Path"
    }
}

# Signe un fichier (exe, dll, msi…) en Authenticode, puis vérifie le résultat.
function Set-ReleaseSignature {
    param(
        [Parameter(Mandatory)]
        [string]$Path,
        [Parameter(Mandatory)]
        [System.Security.Cryptography.X509Certificates.X509Certificate2]$Certificate,
        # Serveur d'horodatage ; vide pour ne pas horodater.
        [string]$TimestampServer
    )
    $parameters = @{
        LiteralPath   = $Path
        Certificate   = $Certificate
        HashAlgorithm = 'SHA256'
    }
    if ($TimestampServer) {
        $parameters.TimestampServer = $TimestampServer
    }
    $null = Set-AuthenticodeSignature @parameters
    Assert-AuthenticodeSignature -Path $Path -Certificate $Certificate -RequireTimestamp:([bool]$TimestampServer)
}

# Écrit la signature détachée (CMS / PKCS #7, encodage DER) d'un fichier.
function New-DetachedSignature {
    param(
        [Parameter(Mandatory)]
        [string]$ContentPath,
        [Parameter(Mandatory)]
        [string]$SignaturePath,
        [Parameter(Mandatory)]
        [System.Security.Cryptography.X509Certificates.X509Certificate2]$Certificate
    )
    [byte[]]$bytes = [System.IO.File]::ReadAllBytes($ContentPath)
    $content = [System.Security.Cryptography.Pkcs.ContentInfo]::new($bytes)
    $cms = [System.Security.Cryptography.Pkcs.SignedCms]::new($content, $true)
    $signer = [System.Security.Cryptography.Pkcs.CmsSigner]::new($Certificate)
    $signer.DigestAlgorithm = [System.Security.Cryptography.Oid]::new($script:Sha256Oid)
    $signer.IncludeOption = [System.Security.Cryptography.X509Certificates.X509IncludeOption]::EndCertOnly
    $null = $signer.SignedAttributes.Add([System.Security.Cryptography.Pkcs.Pkcs9SigningTime]::new())
    $cms.ComputeSignature($signer, $true)
    [System.IO.File]::WriteAllBytes($SignaturePath, $cms.Encode())
}

# Vérifie une signature détachée : elle doit correspondre au contenu et avoir été
# faite avec le certificat attendu.
function Assert-DetachedSignature {
    param(
        [Parameter(Mandatory)]
        [string]$ContentPath,
        [Parameter(Mandatory)]
        [string]$SignaturePath,
        [Parameter(Mandatory)]
        [System.Security.Cryptography.X509Certificates.X509Certificate2]$Certificate
    )
    [byte[]]$bytes = [System.IO.File]::ReadAllBytes($ContentPath)
    $content = [System.Security.Cryptography.Pkcs.ContentInfo]::new($bytes)
    $cms = [System.Security.Cryptography.Pkcs.SignedCms]::new($content, $true)
    $cms.Decode([System.IO.File]::ReadAllBytes($SignaturePath))
    # Vérifie le calcul de la signature ; la chaîne de confiance n'a pas de sens
    # pour un certificat auto-signé : on compare ensuite le certificat du
    # signataire à celui attendu.
    try {
        $cms.CheckSignature($true)
    } catch {
        throw "La signature $SignaturePath ne correspond pas au contenu de $ContentPath : $($_.Exception.GetBaseException().Message)"
    }
    if ($cms.SignerInfos.Count -ne 1) {
        throw "Signature inattendue : $($cms.SignerInfos.Count) signataires dans $SignaturePath"
    }
    $signerCertificate = $cms.SignerInfos[0].Certificate
    if (-not $signerCertificate -or $signerCertificate.Thumbprint -ne $Certificate.Thumbprint) {
        throw "La signature n'a pas été faite avec le certificat attendu : $SignaturePath"
    }
}
