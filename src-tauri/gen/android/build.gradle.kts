buildscript {
    repositories {
        google()
        mavenCentral()
    }
    dependencies {
        classpath("com.android.tools.build:gradle:8.11.0")
        classpath("org.jetbrains.kotlin:kotlin-gradle-plugin:1.9.25")
    }
}

// ── Le vérificateur de certificats HTTPS, moitié Java ────────────────────
//
// `rustls-platform-verifier` vérifie les certificats HTTPS avec le magasin de
// confiance d'Android, ce qui passe par une classe Java : `CertificateVerifier`.
// Elle n'est pas sur Maven Central : le projet la publie dans son propre dépôt,
// sur GitHub (déclaré plus bas, limité au groupe `org.rustls`).
//
// Deux pannes ont déjà eu lieu ici, et toutes deux étaient silencieuses à la
// compilation :
//
//  * sans la classe, chaque connexion HTTPS échoue — « ClassNotFoundException:
//    org.rustls.platformverifier.CertificateVerifier » ;
//  * avec la version 0.1.1, le certificat de Google était déclaré **révoqué**
//    à tort (« Certificate does not specify OCSP responder ») : corrigé en 0.2.0.
//
// # Pourquoi la version est lue dans `Cargo.lock`
//
// La moitié Rust et la moitié Java doivent être de la même version, et c'est
// `Cargo.lock` qui fixe la première. L'écrire ici une seconde fois, à la main,
// c'est programmer le jour où l'une sera mise à jour sans l'autre.
val versionDuVerificateurTls: String = run {
    val verrou = file("../../Cargo.lock").readText()
    Regex("""name = "rustls-platform-verifier-android"\s+version = "([^"]+)"""")
        .find(verrou)
        ?.groupValues
        ?.get(1)
        ?: throw GradleException("rustls-platform-verifier-android absent de Cargo.lock")
}

extra["versionDuVerificateurTls"] = versionDuVerificateurTls

allprojects {
    repositories {
        google()
        mavenCentral()
        // La moitié Java du vérificateur de certificats HTTPS de `rustls`.
        // `includeGroup` : ce dépôt ne doit jamais servir autre chose que lui.
        maven {
            url = uri("https://github.com/rustls/rustls-platform-verifier/raw/maven-archive/android-release-support/maven/")
            content { includeGroup("org.rustls") }
        }
    }
}


tasks.register("clean").configure {
    delete("build")
}


// ── Pourquoi la compilation sort du SSD ──────────────────────────────────
//
// Le projet vit sur un volume exFAT, seul format que macOS et Android
// partagent. exFAT ne connaît pas les attributs étendus : macOS les stocke
// donc dans des fichiers jumeaux « ._quelquechose », invisibles au Finder et
// bien réels pour tout le reste.
//
// Gradle s'y casse les dents de deux façons : son analyse d'instrumentation
// les lit comme s'ils étaient des classes, et son nettoyage échoue à les
// supprimer — « Unable to delete directory … ._shrunk-classpath-snapshot.bin ».
//
// Les sorties de compilation partent donc sur le volume APFS déjà utilisé
// pour le cache Rust : même raisonnement, même endroit. Rien de ce qui s'y
// écrit n'est une source, tout s'y reconstruit.
// Seul `buildSrc` déménage — voir son propre fichier. Les modules du projet
// restent où Tauri les attend : c'est lui qui va chercher l'APK produit, et
// déplacer sa sortie revient à la lui cacher.
