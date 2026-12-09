// Signe un APK avec la clé de signature de JDR Tool.
//
// La clé privée est lue dans le magasin de certificats de l'utilisateur Windows
// (« Windows-MY ») : elle n'est jamais exportée ni écrite dans un fichier. Le
// certificat public passé en argument désigne la clé à utiliser.
//
//   java -cp apksig.jar SignApk.java <certificat.cer> <entree.apk> <sortie.apk>
//
// L'APK d'entrée doit être aligné (zipalign) et non signé. Il reçoit les
// signatures v1 (JAR), v2 et v3 ; le résultat est ensuite revérifié comme le
// ferait un appareil Android, signature JAR comprise.

import com.android.apksig.ApkSigner;
import com.android.apksig.ApkVerifier;
import com.android.apksig.KeyConfig;
import java.io.File;
import java.io.FileInputStream;
import java.io.InputStream;
import java.security.KeyStore;
import java.security.PrivateKey;
import java.security.cert.CertificateFactory;
import java.security.cert.X509Certificate;
import java.util.Enumeration;
import java.util.List;

public class SignApk {
    // L'application demande Android 7.0 au minimum, où seules les signatures v2
    // et v3 comptent. Vérifier aussi pour Android 5.0 oblige à contrôler la
    // signature JAR (v1) : c'est elle que lisent keytool et jarsigner, donc le
    // moyen de vérifier l'APK sans outil Android.
    private static final int OLDEST_CHECKED_PLATFORM = 21;

    public static void main(String[] args) throws Exception {
        if (args.length != 3) {
            System.err.println("Usage : java -cp apksig.jar SignApk.java <certificat.cer> <entree.apk> <sortie.apk>");
            System.exit(2);
        }
        File certificateFile = new File(args[0]);
        File input = new File(args[1]);
        File output = new File(args[2]);

        X509Certificate expected;
        try (InputStream stream = new FileInputStream(certificateFile)) {
            expected = (X509Certificate) CertificateFactory.getInstance("X.509").generateCertificate(stream);
        }

        KeyStore store = KeyStore.getInstance("Windows-MY");
        store.load(null, null);
        String alias = null;
        for (Enumeration<String> aliases = store.aliases(); aliases.hasMoreElements(); ) {
            String candidate = aliases.nextElement();
            if (store.isKeyEntry(candidate) && expected.equals(store.getCertificate(candidate))) {
                alias = candidate;
                break;
            }
        }
        if (alias == null) {
            fail("La clé de signature correspondant à " + certificateFile
                    + " est absente du magasin de certificats de cet utilisateur.");
        }
        PrivateKey key = (PrivateKey) store.getKey(alias, null);
        if (key == null) {
            fail("La clé privée du certificat « " + alias + " » est inaccessible.");
        }

        ApkSigner.SignerConfig signer =
                new ApkSigner.SignerConfig.Builder("JDRTOOL", new KeyConfig.Jca(key), List.of(expected)).build();
        new ApkSigner.Builder(List.of(signer))
                .setInputApk(input)
                .setOutputApk(output)
                .setV1SigningEnabled(true)
                .setV2SigningEnabled(true)
                .setV3SigningEnabled(true)
                .setV4SigningEnabled(false)
                .setCreatedBy("JDR Tool")
                .build()
                .sign();

        ApkVerifier.Result result = new ApkVerifier.Builder(output)
                .setMinCheckedPlatformVersion(OLDEST_CHECKED_PLATFORM)
                .build()
                .verify();
        for (ApkVerifier.IssueWithParams error : result.getErrors()) {
            System.err.println("Erreur : " + error);
        }
        // La signature JAR ne couvre pas les fichiers du dossier META-INF : c'est
        // vrai de tout APK, et les signatures v2 et v3 couvrent le fichier entier.
        // On compte ces avertissements au lieu de les afficher un par un.
        int outsideJarSignature = 0;
        for (ApkVerifier.IssueWithParams warning : result.getWarnings()) {
            if (warning.getIssue() == ApkVerifier.Issue.JAR_SIG_UNPROTECTED_ZIP_ENTRY) {
                outsideJarSignature++;
            } else {
                System.err.println("Avertissement : " + warning);
            }
        }
        if (!result.isVerified()) {
            fail("L'APK signé ne passe pas la vérification.");
        }
        if (!result.isVerifiedUsingV1Scheme()
                || !result.isVerifiedUsingV2Scheme()
                || !result.isVerifiedUsingV3Scheme()) {
            fail("L'APK signé ne porte pas les trois signatures attendues (v1, v2, v3).");
        }
        List<X509Certificate> signers = result.getSignerCertificates();
        if (signers.size() != 1 || !expected.equals(signers.get(0))) {
            fail("L'APK n'est pas signé par le certificat attendu.");
        }

        System.out.println("APK signé : " + output);
        System.out.println("  signatures      : v1 (JAR), v2 et v3 vérifiées");
        System.out.println("  hors v1         : " + outsideJarSignature
                + " fichiers de META-INF, couverts par v2 et v3 seulement");
        System.out.println("  signataire      : " + expected.getSubjectX500Principal().getName());
    }

    private static void fail(String message) {
        System.err.println(message);
        System.exit(1);
    }
}
