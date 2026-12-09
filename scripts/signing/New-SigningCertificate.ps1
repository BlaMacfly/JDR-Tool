#Requires -Version 5.1
<#
.SYNOPSIS
    Crée la clé qui signe les versions publiées de JDR Tool.

.DESCRIPTION
    À exécuter UNE SEULE FOIS, sur le poste de publication (Windows).

    Le certificat est auto-signé. Sa clé privée est créée dans le magasin de
    certificats de l'utilisateur Windows (Cert:\CurrentUser\My) et y reste :
    aucun fichier de clé n'est écrit, aucun mot de passe n'est demandé, et rien
    n'est ajouté aux autorités de confiance de la machine.

    La partie publique est écrite dans docs/signing/jdr-tool-signing.cer, pour
    être publiée avec le dépôt.

    ATTENTION : toutes les versions doivent être signées avec la même clé. Sur
    Android, une application installée ne peut être mise à jour que par un APK
    signé avec la même clé. Sauvegardez-la (voir docs/signing/README.md).

.EXAMPLE
    .\scripts\signing\New-SigningCertificate.ps1 -Subject 'CN=Nom du signataire'
#>
[CmdletBinding()]
param(
    # Nom porté par les signatures, sous la forme CN=… : il est lisible par
    # quiconque examine un fichier signé.
    [Parameter(Mandatory)]
    [string]$Subject,

    # Durée de validité du certificat, en années.
    [ValidateRange(1, 50)]
    [int]$ValidYears = 25
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

. (Join-Path $PSScriptRoot 'SigningTools.ps1')

$publicCertPath = Get-PublishedCertificatePath
if (Test-Path -LiteralPath $publicCertPath) {
    throw "Une clé de signature est déjà publiée ($publicCertPath). En changer empêcherait de mettre à jour les applications déjà installées : supprimez ce fichier vous-même si c'est vraiment ce que vous voulez."
}

# Fournisseur « historique » (CryptoAPI) plutôt que CNG : c'est celui que savent
# utiliser à la fois Authenticode, les signatures CMS de .NET et le magasin
# « Windows-MY » de Java (signature de l'APK).
$certificate = New-SelfSignedCertificate `
    -Type CodeSigningCert `
    -Subject $Subject `
    -FriendlyName 'JDR Tool - signature des versions' `
    -KeyAlgorithm RSA `
    -KeyLength 3072 `
    -HashAlgorithm SHA256 `
    -KeySpec Signature `
    -KeyUsage DigitalSignature `
    -Provider 'Microsoft Enhanced RSA and AES Cryptographic Provider' `
    -KeyExportPolicy Exportable `
    -CertStoreLocation 'Cert:\CurrentUser\My' `
    -NotAfter (Get-Date).AddYears($ValidYears)

# New-SelfSignedCertificate dépose aussi une copie du certificat (sans clé) parmi
# les autorités intermédiaires de l'utilisateur. Elle ne sert à rien ici : on la
# retire pour ne rien laisser d'autre que la clé elle-même.
$intermediateCopy = Join-Path 'Cert:\CurrentUser\CA' $certificate.Thumbprint
if (Test-Path -LiteralPath $intermediateCopy) {
    Remove-Item -LiteralPath $intermediateCopy
}

$null = New-Item -ItemType Directory -Force -Path (Split-Path -Parent $publicCertPath)
Export-PublicCertificate -Certificate $certificate -Path $publicCertPath

Write-Host "Clé de signature créée dans Cert:\CurrentUser\My"
Write-Host "  Sujet            : $($certificate.Subject)"
Write-Host "  Valable jusqu'au : $($certificate.NotAfter.ToString('yyyy-MM-dd'))"
Write-Host "  Empreinte SHA-1  : $($certificate.Thumbprint)"
Write-Host "  Empreinte SHA-256: $(Get-CertificateSha256 -Certificate $certificate)"
Write-Host "Certificat public : $publicCertPath"
Write-Host ''
Write-Host 'Pensez à sauvegarder cette clé : voir docs/signing/README.md.'
