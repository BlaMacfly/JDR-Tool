// Signe un APK avec la clé de signature de JDR Tool.
//
// La clé privée est lue dans le magasin de certificats de l'utilisateur Windows
// (« Windows-MY ») : elle n'est jamais exportée ni écrite dans un fichier. Le
// certificat public passé en argument désigne la clé à utiliser.
//
//   java -cp apksig.jar SignApk.java <certificat.cer> <entree.apk> <sortie.apk>
//
// L'APK d'entrée doit être aligné (zipalign) et non signé. Après signature, le
// résultat est revérifié comme le ferait un appareil Android.

import com.android.apksig.ApkSigner;
import com.android.apksig.ApkVerifier;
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
                new ApkSigner.SignerConfig.Builder("JDRTOOL", key, List.of(expected)).build();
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

        ApkVerifier.Result result = new ApkVerifier.Builder(output).build().verify();
        for (ApkVerifier.IssueWithParams error : result.getErrors()) {
            System.err.println("Erreur : " + error);
        }
        for (ApkVerifier.IssueWithParams warning : result.getWarnings()) {
            System.err.println("Avertissement : " + warning);
        }
        if (!result.isVerified()) {
            fail("L'APK signé ne passe pas la vérification.");
        }
        List<X509Certificate> signers = result.getSignerCertificates();
        if (signers.size() != 1 || !expected.equals(signers.get(0))) {
            fail("L'APK n'est pas signé par le certificat attendu.");
        }

        System.out.println("APK signé : " + output);
        System.out.println("  schéma v1 (JAR) : " + result.isVerifiedUsingV1Scheme());
        System.out.println("  schéma v2       : " + result.isVerifiedUsingV2Scheme());
        System.out.println("  schéma v3       : " + result.isVerifiedUsingV3Scheme());
        System.out.println("  signataire      : " + expected.getSubjectX500Principal().getName());
    }

    private static void fail(String message) {
        System.err.println(message);
        System.exit(1);
    }
}
