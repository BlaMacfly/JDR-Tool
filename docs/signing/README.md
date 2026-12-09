# Signature des versions de JDR Tool

Chaque fichier publié sur la page des
[versions](https://github.com/BlaMacfly/JDR-Tool/releases) est signé
numériquement. Cette page explique ce qui est signé, ce que la signature
garantit — et ce qu'elle ne garantit pas — et comment la vérifier.

## Le certificat

| | |
|---|---|
| Type | certificat de signature de code, auto-signé, RSA 3072 bits |
| Validité | du 9 décembre 2026 au 9 décembre 2051 |
| Empreinte SHA-1 | `155CF1484DD720EE4BEDCA462988EC1A91B381B4` |
| Empreinte SHA-256 | `A2:67:90:31:EA:D0:DA:3D:45:F7:EA:13:C4:E8:AD:80:96:DE:89:44:2A:6D:54:40:A5:04:66:DE:FF:5F:57:60` |
| Fichier | [`jdr-tool-signing.cer`](jdr-tool-signing.cer) (partie publique, format PEM) |

La même empreinte SHA-256, écrite comme l'affichent les outils Android :
`a2679031ead0da3d45f7ea13c4e8ad8096de89442a6d5440a50466deff5f5760`.

## Ce qui est signé

| Fichiers | Signature |
|---|---|
| `jdr-tool.exe`, `jdr-server.exe`, installeurs `.exe` et `.msi` (Windows) | Authenticode, SHA-256, horodatée |
| `.apk` (Android) | signature d'APK, schémas v1, v2 et v3 |
| **Tous** les fichiers d'une version, Linux compris | `SHA256SUMS.txt` donne la somme de contrôle de chaque fichier ; `SHA256SUMS.txt.p7s` est la signature de cette liste |

## Ce que la signature garantit, et ses limites

Le certificat est **auto-signé** : il n'a pas été délivré par une autorité de
certification.

- **Garanti** : un fichier dont la signature correspond à l'empreinte ci-dessus
  a bien été produit avec la clé de l'auteur, et n'a pas été modifié depuis.
  Toutes les versions sont signées avec cette même clé.
- **Non garanti** : aucune autorité n'atteste l'identité du signataire. C'est en
  comparant l'empreinte à celle de cette page que vous faites le lien avec ce
  dépôt.
- **Sous Windows**, la signature est donc affichée comme non approuvée : le
  contrôle de compte annonce un « éditeur inconnu » et SmartScreen peut afficher
  un avertissement au premier lancement. C'est attendu ; seul un certificat
  payant, délivré par une autorité, ferait disparaître ces messages.
- **Sous Android**, l'auto-signature est la norme : le système vérifie seulement
  que les mises à jour sont signées avec la même clé que la version installée.

## Vérifier un téléchargement

Téléchargez, en plus des fichiers voulus, `SHA256SUMS.txt`,
`SHA256SUMS.txt.p7s` et le certificat [`jdr-tool-signing.cer`](jdr-tool-signing.cer).

### 1. La liste des sommes de contrôle est-elle authentique ?

Avec OpenSSL (Linux, macOS, Git pour Windows) :

```sh
openssl cms -verify -binary -inform DER \
  -in SHA256SUMS.txt.p7s -content SHA256SUMS.txt \
  -CAfile jdr-tool-signing.cer -purpose any -out /dev/null
```

La réponse attendue est `CMS Verification successful`.

Avec Windows PowerShell, sans rien installer :

```powershell
Add-Type -AssemblyName System.Security
$liste = [System.Security.Cryptography.Pkcs.ContentInfo]::new([byte[]][IO.File]::ReadAllBytes("$PWD\SHA256SUMS.txt"))
$cms = [System.Security.Cryptography.Pkcs.SignedCms]::new($liste, $true)
$cms.Decode([IO.File]::ReadAllBytes("$PWD\SHA256SUMS.txt.p7s"))
$cms.CheckSignature($true)
$cms.SignerInfos[0].Certificate.Thumbprint
```

`CheckSignature` affiche une erreur si la liste a été modifiée ; la dernière
ligne doit afficher l'empreinte SHA-1 du tableau ci-dessus.

### 2. Les fichiers correspondent-ils à la liste ?

Sous Linux ou macOS :

```sh
sha256sum -c SHA256SUMS.txt --ignore-missing
```

Sous Windows PowerShell, comparez le résultat à la ligne du fichier dans
`SHA256SUMS.txt` :

```powershell
(Get-FileHash .\JDR-Tool_0.1.0_windows_x64-setup.exe -Algorithm SHA256).Hash.ToLower()
```

### 3. Windows : la signature de l'exécutable

Clic droit sur le fichier › *Propriétés* › *Signatures numériques* ›
*Détails* › *Afficher le certificat* › *Détails* : l'empreinte doit être celle
du tableau. Ou bien :

```powershell
$signature = Get-AuthenticodeSignature .\JDR-Tool_0.1.0_windows_x64-setup.exe
$signature.SignerCertificate.Thumbprint
$signature.Status
```

L'empreinte doit être celle du tableau. L'état affiché est `UnknownError`
(certificat auto-signé, donc non rattaché à une autorité) : c'est normal.
`HashMismatch` signifierait que le fichier a été modifié après sa signature, et
`NotSigned` qu'il n'est pas signé.

### 4. Android : la signature de l'APK

Avec les outils du SDK Android :

```sh
apksigner verify --print-certs JDR-Tool_0.1.0_android.apk
```

La ligne `certificate SHA-256 digest` doit donner l'empreinte SHA-256 ci-dessus.

Sans le SDK Android, un simple JDK suffit pour lire le certificat du
signataire :

```sh
keytool -printcert -jarfile JDR-Tool_0.1.0_android.apk
```

`keytool` ne lit que la signature JAR (v1) et affiche l'empreinte sans vérifier
l'intégrité du fichier : pour celle-ci, utilisez `apksigner`, ou la somme de
contrôle de l'étape 2. Android, lui, vérifie les signatures v2 et v3 à
l'installation et refuse un APK modifié.

## Pour qui publie

Les fichiers sont signés sur le poste de publication par
[`scripts/publish-release.ps1`](../../scripts/publish-release.ps1) ;
l'intégration continue construit et essaie les livrables, mais ne détient
aucune clé.

Une version se publie en deux temps, une fois son tag poussé et le workflow
« Livrables » terminé :

```powershell
.\scripts\publish-release.ps1 -Tag v1.2.3            # prépare, signe et vérifie ; rien ne quitte le poste
.\scripts\publish-release.ps1 -Tag v1.2.3 -Publish   # publie exactement ce qui a été préparé
```

La publication dépose d'abord les fichiers dans un brouillon de version. Le
workflow [Vérification d'une version](../../.github/workflows/verify-release.yml)
les reprend alors tels que GitHub les servira — signature de la liste, somme de
chaque fichier, signataire de l'APK, installation de l'APK signé sur des
émulateurs Android, installation de chaque installeur Windows sur une machine
vierge — et la version n'est rendue publique que s'il réussit. Ce workflow peut
être relancé à tout moment sur une version déjà publiée.

Avant de poser le tag, la même chaîne se répète à blanc sur le commit courant,
une fois le workflow « Livrables » lancé à la demande et réussi pour ce commit :

```powershell
.\scripts\publish-release.ps1 -Rehearsal            # la même préparation, sans tag
.\scripts\publish-release.ps1 -Rehearsal -Publish   # le même dépôt : brouillon, vérification, puis suppression
```

Une répétition ne crée aucun tag et ne publie rien : son brouillon, que
personne d'autre ne voit, est supprimé à la fin, qu'elle ait réussi ou non.

La clé privée se trouve dans le magasin de certificats de l'utilisateur Windows
(`Cert:\CurrentUser\My`), créée par
[`scripts/signing/New-SigningCertificate.ps1`](../../scripts/signing/New-SigningCertificate.ps1).
Elle n'existe nulle part ailleurs.

**Sauvegardez-la.** Si elle est perdue, les versions suivantes devront être
signées avec une autre clé : sous Android, les utilisateurs devront alors
désinstaller l'application avant de pouvoir installer la nouvelle version.

```powershell
# Choisissez un mot de passe solide et rangez le fichier hors du dépôt, en lieu sûr.
$motDePasse = Read-Host -AsSecureString 'Mot de passe de la sauvegarde'
Export-PfxCertificate -Cert Cert:\CurrentUser\My\155CF1484DD720EE4BEDCA462988EC1A91B381B4 `
    -FilePath D:\sauvegarde\jdr-tool-signature.pfx -Password $motDePasse
```

Pour la restaurer sur un autre poste ou après une réinstallation :

```powershell
$motDePasse = Read-Host -AsSecureString 'Mot de passe de la sauvegarde'
Import-PfxCertificate -FilePath D:\sauvegarde\jdr-tool-signature.pfx `
    -CertStoreLocation Cert:\CurrentUser\My -Exportable -Password $motDePasse
```

Le fichier `.pfx` contient la clé privée : il ne doit jamais être ajouté au
dépôt (le `.gitignore` l'exclut), ni envoyé à qui que ce soit.
