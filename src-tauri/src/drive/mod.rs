//! La synchronisation par Google Drive — une extension, éteinte par défaut.
//!
//! # Pourquoi elle existe à côté de la synchronisation par Wi-Fi
//!
//! Celle-là demande que les deux appareils soient sur le même réseau, allumés
//! en même temps. Drive sert de boîte aux lettres : le téléphone dépose son
//! état au bureau, le Mac le relève le soir. L'échange devient **asynchrone**.
//!
//! # Pourquoi elle ne change rien à la promesse « hors ligne »
//!
//! Rien ne part tant qu'on ne s'est pas connecté, d'un geste explicite. Et
//! même connecté, rien ne part tant qu'on ne demande pas une synchronisation.
//! Onzer sans compte Google fonctionne exactement comme avant.
//!
//! # Ce qui circule
//!
//! ```text
//! Onzer/
//! └── etat/
//!     ├── macbook-air-de-carlos.json   ← l'état complet de chaque appareil
//!     └── telephone.json
//! ```
//!
//! Le même état que celui de la synchronisation par Wi-Fi, passé au même
//! moteur de fusion, avec la même portée. Seul le transport change.
//!
//! Les fichiers audio voyagent à part, dans `Onzer/bibliotheque/` (voir
//! `fichiers.rs`) : on les envoie et on les récupère sur demande, parce qu'un
//! premier envoi de vingt gigaoctets ne se fait pas en passant.

pub mod api;
pub mod fichiers;
pub mod identifiants;
pub mod oauth;

#[cfg(target_os = "macos")]
mod jetons;

use serde::Serialize;
use sqlx::SqlitePool;

use crate::core::{OnzerError, PathResolver, Result};
use crate::sync::client::RapportSync;
use crate::sync::etat;
use crate::sync::fusion::{fusionner, EtatSync, LectureSync, Portee};

/// Le client HTTP de tout le module, partagé.
///
/// # Pourquoi un seul
///
/// Un client garde ses connexions ouvertes et les réutilise. En recréer un par
/// requête, c'était refaire à chaque fois la poignée de main TLS — deux
/// allers-retours vers Google avant le moindre octet utile — et l'envoi d'une
/// bibliothèque plafonnait au quart de la ligne. `reqwest::Client` se clone
/// pour rien : c'est un compteur de références vers le même réservoir.
///
/// # Pourquoi HTTP/1.1
///
/// En HTTP/2, la bibliothèque `h2` se protège des inondations de petits
/// paquets : au-delà d'un certain nombre sur une connexion, elle la coupe —
/// « detected excessive load generating behavior (too_many_data_frames) ».
/// Les serveurs de Google découpent justement les gros téléchargements en une
/// multitude de petits paquets, et une connexion réutilisée accumule le
/// compte : la lecture de l'état du téléphone s'arrêtait net, à tort.
/// HTTP/1.1 n'a pas ce compteur ; plusieurs connexions gardées ouvertes y
/// font le travail des flux parallèles de HTTP/2.
///
/// # Pourquoi un délai si long
///
/// Il s'applique à la requête entière, contenu compris : un FLAC de quarante
/// mégaoctets sur une connexion montante modeste doit avoir le temps de
/// passer. La connexion elle-même, elle, abandonne vite.
pub(crate) fn http() -> Result<reqwest::Client> {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let client = reqwest::Client::builder()
        .http1_only()
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(|e| OnzerError::Invalid(format!("client HTTP : {e}")))?;
    Ok(CLIENT.get_or_init(|| client).clone())
}

/// Le nom du dossier, à la racine du Drive.
const RACINE: &str = "Onzer";
const DOSSIER_ETAT: &str = "etat";

/// Ce que l'écran affiche.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Statut {
    /// La connexion est possible sur cet appareil, dans cette version.
    pub disponible: bool,
    pub connecte: bool,
    pub compte: Option<String>,
}

/// Ce qu'une synchronisation par Drive a donné.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RapportDrive {
    /// L'état : un rapport par appareil relevé.
    pub appareils: Vec<RapportSync>,
    /// Les morceaux déposés parce qu'un autre appareil ne les avait pas.
    pub envoyes: usize,
    /// Les morceaux récupérés et rangés ici.
    pub recus: usize,
    /// Manquants ici, que l'autre appareil n'a pas encore déposés.
    pub absents: usize,
    /// Ce qui a empêché le passage des fichiers, si quelque chose l'a fait.
    ///
    /// L'état, lui, est passé : un Lexar débranché n'est pas une raison de
    /// perdre les favoris qu'on vient de recevoir.
    pub probleme_fichiers: Option<String>,
}

/// Le nom du fichier d'état d'un appareil.
///
/// # Pourquoi le nom est réduit à des lettres et des tirets
///
/// « MacBook Air de Carlos » contient des espaces, peut contenir une
/// apostrophe ou un accent ; le nom du fichier, lui, doit rester le même d'une
/// synchronisation à l'autre et d'une plateforme à l'autre, sans quoi chaque
/// appareil déposerait un nouveau fichier au lieu de remplacer le sien.
///
/// # Pourquoi un suffixe tiré du nom complet
///
/// Réduire aux lettres latines confond des noms différents : deux appareils
/// nommés en cyrillique, ou par un emoji, tomberaient tous deux sur le même
/// fichier et s'écraseraient — chacun prenant ensuite celui de l'autre pour le
/// sien. Huit caractères de l'empreinte du nom **brut** les départagent, et
/// restent les mêmes tant que le nom ne change pas.
pub fn nom_de_fichier(appareil: &str) -> String {
    use unicode_normalization::UnicodeNormalization;

    // Pas `naming::normalize_key` : ses substitutions sont faites pour des
    // noms d'artistes (« ! » y devient « i », pour « P!nk »), pas pour un nom
    // d'appareil. On ne garde ici que la décomposition des accents.
    let mut nom = String::new();
    for c in appareil.nfd().filter(|c| c.is_ascii() || c.is_alphanumeric()) {
        if c.is_ascii_alphanumeric() {
            nom.push(c.to_ascii_lowercase());
        } else if !nom.ends_with('-') && !nom.is_empty() {
            nom.push('-');
        }
    }
    let nom = nom.trim_end_matches('-');
    let empreinte = blake3::hash(appareil.as_bytes()).to_hex();
    let suffixe = &empreinte.as_str()[..8];
    if nom.is_empty() {
        format!("appareil-{suffixe}.json")
    } else {
        format!("{nom}-{suffixe}.json")
    }
}

// ════════════════════════════════════════════════════════════════════════════
//  Connexion — le Mac seulement, pour l'instant
// ════════════════════════════════════════════════════════════════════════════

#[cfg(target_os = "macos")]
mod connexion {
    use std::time::{Duration, Instant};

    use sqlx::SqlitePool;

    use super::{api, identifiants, jetons, oauth, Statut};
    use crate::core::{OnzerError, Result};

    /// Le jeton d'accès en cours, gardé en mémoire seulement.
    ///
    /// Il ne vaut qu'une heure : le ranger dans le Trousseau ne servirait à
    /// rien, et le redemander à Google avant chaque appel en coûterait un de
    /// plus à chaque fois.
    struct Acces {
        jeton: String,
        expire: Instant,
    }

    fn memoire() -> &'static tokio::sync::Mutex<Option<Acces>> {
        static ACCES: std::sync::OnceLock<tokio::sync::Mutex<Option<Acces>>> =
            std::sync::OnceLock::new();
        ACCES.get_or_init(|| tokio::sync::Mutex::new(None))
    }

    // # Pourquoi le Trousseau passe par `spawn_blocking`
    //
    // Ses appels attendent sans rendre la main — et macOS peut afficher
    // « Autoriser l'accès au Trousseau », ce qu'il fait après chaque
    // recompilation. Tant que l'utilisateur ne répond pas, le fil reste pris.
    // Les tâches asynchrones partagent quelques fils : en bloquer un ralentit
    // tout le reste. `spawn_blocking` les envoie sur un fil à part.
    async fn bloquant<T: Send + 'static>(
        travail: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        tokio::task::spawn_blocking(travail)
            .await
            .map_err(|e| OnzerError::Invalid(format!("Trousseau interrompu : {e}")))?
    }

    pub async fn statut(_pool: &SqlitePool) -> Result<Statut> {
        let disponible = identifiants::bureau().is_some();
        let connexion = if disponible { bloquant(jetons::lire).await? } else { None };
        Ok(Statut {
            disponible,
            connecte: connexion.is_some(),
            compte: connexion.and_then(|c| c.compte),
        })
    }

    pub async fn connecter(_pool: &SqlitePool) -> Result<Statut> {
        let ids = identifiants::exiger_bureau()?;
        let obtenus = oauth::connecter(ids).await?;

        let rafraichissement = obtenus.refresh_token.clone().ok_or_else(|| {
            OnzerError::Invalid(
                "Google n'a pas accordé de connexion durable. Réessaie.".to_string(),
            )
        })?;

        // Le nom du compte est un confort : son absence ne doit pas faire
        // échouer une connexion par ailleurs réussie.
        let compte = api::compte(&obtenus.access_token).await.ok().flatten();

        let a_garder = jetons::Connexion {
            rafraichissement,
            compte: compte.clone(),
        };
        bloquant(move || jetons::ecrire(&a_garder)).await?;
        retenir(&obtenus.access_token, obtenus.expires_in).await;

        Ok(Statut {
            disponible: true,
            connecte: true,
            compte,
        })
    }

    pub async fn deconnecter(pool: &SqlitePool) -> Result<Statut> {
        if let Some(connexion) = bloquant(jetons::lire).await? {
            // Révoquer d'abord : si Google est injoignable, on le dit, plutôt
            // que d'oublier localement un accès qui resterait ouvert là-bas.
            oauth::revoquer(&connexion.rafraichissement).await?;
        }
        bloquant(jetons::effacer).await?;
        oublier_acces().await;
        statut(pool).await
    }

    /// Sur le Mac, `jeton` efface déjà la connexion morte du Trousseau.
    pub async fn connexion_perdue(_pool: &SqlitePool) {}

    /// Oublie le jeton d'accès en mémoire — après un refus 401 de Drive.
    pub async fn oublier_acces() {
        *memoire().lock().await = None;
    }

    async fn retenir(jeton: &str, duree_s: u64) {
        // Une minute de marge : un jeton qui expire pendant l'envoi d'un
        // fichier ferait échouer l'envoi à quatre-vingt-dix pour cent.
        let duree = Duration::from_secs(duree_s.saturating_sub(60));
        *memoire().lock().await = Some(Acces {
            jeton: jeton.to_string(),
            expire: Instant::now() + duree,
        });
    }

    /// Un jeton d'accès valide, rafraîchi au besoin.
    pub async fn jeton() -> Result<String> {
        if let Some(acces) = memoire().lock().await.as_ref() {
            if Instant::now() < acces.expire {
                return Ok(acces.jeton.clone());
            }
        }

        let ids = identifiants::exiger_bureau()?;
        let connexion = bloquant(jetons::lire).await?.ok_or_else(|| {
            OnzerError::Invalid("pas de compte Google connecté.".to_string())
        })?;

        let neufs = match oauth::rafraichir(ids, &connexion.rafraichissement).await {
            Ok(neufs) => neufs,
            // Révoqué, expiré (sept jours en mode test), mot de passe changé :
            // la connexion est morte. La garder ferait afficher « connecté »
            // à un écran dont chaque synchronisation échouerait.
            Err(OnzerError::Invalid(message)) if message == oauth::EXPIREE => {
                bloquant(jetons::effacer).await?;
                return Err(OnzerError::Invalid(message));
            }
            Err(autre) => return Err(autre),
        };
        // Google peut faire tourner le jeton de rafraîchissement ; s'il en
        // donne un nouveau, l'ancien cessera bientôt de marcher.
        if let Some(nouveau) = neufs.refresh_token.clone() {
            let a_garder = jetons::Connexion {
                rafraichissement: nouveau,
                compte: connexion.compte,
            };
            bloquant(move || jetons::ecrire(&a_garder)).await?;
        }
        retenir(&neufs.access_token, neufs.expires_in).await;
        Ok(neufs.access_token)
    }
}

/// Sur Android, ce sont les services Google Play qui tiennent l'autorisation.
///
/// # Ce qu'Onzer garde, et pourquoi c'est peu
///
/// Aucun jeton : on en redemande un à chaque synchronisation, et les services
/// Google le rendent sans rien montrer tant que l'accord tient. Onzer ne retient
/// que **le fait** d'être connecté, et l'adresse du compte, pour l'afficher —
/// rien qui ouvre quoi que ce soit. Un réglage ordinaire de la base suffit.
#[cfg(target_os = "android")]
mod connexion {
    use serde::{Deserialize, Serialize};
    use sqlx::SqlitePool;

    use super::{api, oauth, Statut};
    use crate::core::{OnzerError, Result};
    use crate::db::settings;

    const CLE: &str = "drive_connexion";

    #[derive(Serialize, Deserialize)]
    struct Memoire {
        compte: Option<String>,
    }

    /// Ce que Kotlin répond quand l'accord a été retiré.
    const RECONNEXION: &str = "reconnexion nécessaire";

    pub async fn statut(pool: &SqlitePool) -> Result<Statut> {
        let memoire = settings::get::<Memoire>(pool, CLE).await?;
        Ok(Statut {
            disponible: true,
            connecte: memoire.is_some(),
            compte: memoire.and_then(|m| m.compte),
        })
    }

    pub async fn connecter(pool: &SqlitePool) -> Result<Statut> {
        let jeton = crate::android::jeton_google(true)
            .await
            .map_err(|e| OnzerError::Invalid(format!("connexion à Google impossible : {e}")))?;

        // Le nom du compte est un confort : son absence ne fait pas échouer
        // une connexion par ailleurs réussie.
        let compte = api::compte(&jeton).await.ok().flatten();
        settings::set(pool, CLE, &Memoire { compte: compte.clone() }).await?;

        Ok(Statut {
            disponible: true,
            connecte: true,
            compte,
        })
    }

    pub async fn deconnecter(pool: &SqlitePool) -> Result<Statut> {
        // Révoquer chez Google retire l'accord lui-même — sans quoi les
        // services Play continueraient de rendre des jetons à la prochaine
        // connexion, sans rien demander. Un accord déjà retiré n'a rien à
        // révoquer : on oublie quand même.
        if let Ok(jeton) = crate::android::jeton_google(false).await {
            oauth::revoquer(&jeton).await?;
        }
        connexion_perdue(pool).await;
        statut(pool).await
    }

    pub async fn connexion_perdue(pool: &SqlitePool) {
        let _ = settings::set(pool, CLE, &serde_json::Value::Null).await;
    }

    /// Les services Google gèrent eux-mêmes la fraîcheur du jeton.
    pub async fn oublier_acces() {}

    pub async fn jeton() -> Result<String> {
        crate::android::jeton_google(false).await.map_err(|e| {
            OnzerError::Invalid(if e == RECONNEXION {
                oauth::EXPIREE.to_string()
            } else {
                format!("Google : {e}")
            })
        })
    }
}

#[cfg(not(any(target_os = "macos", target_os = "android")))]
mod connexion {
    use sqlx::SqlitePool;

    use super::Statut;
    use crate::core::{OnzerError, Result};

    fn indisponible() -> OnzerError {
        OnzerError::Invalid(
            "la synchronisation par Google Drive n'est pas disponible sur cet appareil.".to_string(),
        )
    }

    pub async fn statut(_pool: &SqlitePool) -> Result<Statut> {
        Ok(Statut {
            disponible: false,
            connecte: false,
            compte: None,
        })
    }
    pub async fn connecter(_pool: &SqlitePool) -> Result<Statut> {
        Err(indisponible())
    }
    pub async fn deconnecter(pool: &SqlitePool) -> Result<Statut> {
        statut(pool).await
    }
    pub async fn connexion_perdue(_pool: &SqlitePool) {}
    pub async fn oublier_acces() {}
    pub async fn jeton() -> Result<String> {
        Err(indisponible())
    }
}

pub use connexion::{connecter, deconnecter, statut};

// ════════════════════════════════════════════════════════════════════════════
//  Synchroniser
// ════════════════════════════════════════════════════════════════════════════

/// Relève les états des autres appareils, les fusionne, puis dépose le nôtre.
///
/// # Pourquoi déposer **après** avoir fusionné
///
/// L'état déposé doit contenir ce qu'on vient de recevoir : avec trois
/// appareils, le favori du téléphone arrive ainsi à l'iPad par le Mac, sans
/// attendre que le téléphone et l'iPad se croisent un jour.
pub async fn synchroniser(
    pool: &SqlitePool,
    lecture: Option<LectureSync>,
    portee: &Portee,
) -> Result<RapportDrive> {
    let resultat = synchroniser_avec_le_jeton(pool, lecture, portee).await;

    // Un 401 : le jeton d'accès gardé en mémoire ne vaut plus rien. L'oublier
    // fait qu'au prochain essai on en redemandera un, au lieu de le présenter
    // encore jusqu'à son heure d'expiration prévue.
    if let Err(OnzerError::Invalid(message)) = &resultat {
        if message == api::NON_RECONNU {
            connexion::oublier_acces().await;
        }
        // L'accord a été retiré : l'écran ne doit plus dire « connecté ».
        if message == oauth::EXPIREE {
            connexion::connexion_perdue(pool).await;
        }
    }
    resultat
}

async fn synchroniser_avec_le_jeton(
    pool: &SqlitePool,
    lecture: Option<LectureSync>,
    portee: &Portee,
) -> Result<RapportDrive> {
    let jeton = connexion::jeton().await?;

    let racine = api::dossier(&jeton, RACINE, None).await?;
    let dossier_etat = api::dossier(&jeton, DOSSIER_ETAT, Some(&racine)).await?;

    let mut local = etat::lire(pool, lecture.clone()).await?;
    let le_mien = nom_de_fichier(&local.appareil);
    let alias = etat::alias(pool).await?;

    let mut rapport = RapportDrive::default();

    for distant in etats_distants(&jeton, &dossier_etat, &le_mien, &local.appareil).await? {
        let resultat = fusionner(&local, &distant, &alias, portee);
        let appliques =
            etat::appliquer(pool, &distant.appareil, &resultat.changements, &resultat.arbitrages)
                .await?;
        let chez_eux = fusionner(&distant, &local, &alias, portee).manquants.len();

        // # Pourquoi relire après chaque appareil
        //
        // Le suivant doit être comparé à ce que nous sommes **devenus**, pas à
        // ce que nous étions avant la boucle. Sinon, un « je n'aime plus »
        // ancien du deuxième appareil écraserait le « j'aime » récent que le
        // premier vient d'apporter : la date la plus récente ne gagne que si
        // elle est là pour être comparée.
        if appliques > 0 {
            local = etat::lire(pool, lecture.clone()).await?;
        }

        rapport.appareils.push(RapportSync::compter(
            &distant.appareil,
            &resultat.changements,
            resultat.arbitrages.len(),
            resultat.manquants,
            chez_eux,
            resultat.reprise,
        ));
    }

    // Relu après la fusion : c'est l'état enrichi qu'on dépose.
    let a_deposer = etat::lire(pool, lecture).await?;
    let contenu = serde_json::to_vec(&a_deposer)
        .map_err(|e| OnzerError::Invalid(format!("état impossible à sérialiser : {e}")))?;
    api::deposer(&jeton, &dossier_etat, &le_mien, contenu, "application/json").await?;

    tracing::info!(appareils = rapport.appareils.len(), "synchronisation par Drive faite");
    Ok(rapport)
}

/// La synchronisation complète : l'état, puis les fichiers dans les deux sens.
///
/// # Pourquoi tout dans un seul geste
///
/// « Synchroniser » ne transportait que l'état ; les fichiers attendaient deux
/// autres boutons. Un morceau présent sur le Mac n'arrivait donc jamais sur le
/// téléphone, alors qu'on venait de « synchroniser » — c'est exactement ce que
/// le mot promet. Chaque synchronisation envoie maintenant ce qui manque aux
/// autres, puis récupère ce qui manque ici.
///
/// L'envoi est **ciblé** : seulement ce que les autres n'ont pas. Le miroir
/// complet de la bibliothèque reste un geste à part, parce qu'il dure des heures.
pub async fn synchroniser_tout(
    pool: &SqlitePool,
    paths: &PathResolver,
    lecture: Option<LectureSync>,
    portee: &Portee,
    avancer: impl Fn(usize, usize, &str),
) -> Result<RapportDrive> {
    let mut rapport = synchroniser(pool, lecture.clone(), portee).await?;

    // Les fichiers ne demandent pas la même chose que l'état : un disque de
    // musique branché. Sans lui, on le dit, et l'état reçu reste acquis.
    let mut noter = |erreur: OnzerError| {
        if rapport.probleme_fichiers.is_none() {
            rapport.probleme_fichiers = Some(erreur.to_string());
        }
    };

    if portee.morceaux {
        match envoyer_les_morceaux(pool, paths, Etendue::Attendus, &avancer).await {
            Ok(envoi) => {
                rapport.envoyes = envoi.envoyes;
                if let Some(erreur) = envoi.premiere_erreur {
                    noter(OnzerError::Invalid(erreur));
                }
            }
            Err(erreur) => noter(erreur),
        }

        match recuperer_les_manquants(pool, paths, lecture, portee, &avancer).await {
            Ok(reception) => {
                rapport.recus = reception.recus;
                rapport.absents = reception.absents;
                if let Some(erreur) = reception.premiere_erreur {
                    noter(OnzerError::Invalid(erreur));
                }
            }
            Err(erreur) => noter(erreur),
        }
    }

    Ok(rapport)
}

/// Les états déposés par les autres appareils.
async fn etats_distants(
    jeton: &str,
    dossier_etat: &str,
    le_mien: &str,
    appareil: &str,
) -> Result<Vec<EtatSync>> {
    let mut etats = Vec::new();
    for fichier in api::lister(jeton, dossier_etat).await? {
        if fichier.name == le_mien || !fichier.name.ends_with(".json") {
            continue;
        }

        let octets = api::lire(jeton, &fichier.id).await?;
        match serde_json::from_slice::<EtatSync>(&octets) {
            // Le même appareil sous un autre nom de fichier (renommé
            // entre-temps) : fusionner avec soi-même ne produirait que du bruit.
            Ok(distant) if distant.appareil == appareil => {}
            Ok(distant) => etats.push(distant),
            // Un fichier abîmé — envoi interrompu, version future du format —
            // ne doit pas empêcher de fusionner les autres.
            Err(erreur) => {
                tracing::warn!(fichier = %fichier.name, %erreur, "état Drive illisible, ignoré");
            }
        }
    }
    Ok(etats)
}

// ════════════════════════════════════════════════════════════════════════════
//  Les fichiers audio
// ════════════════════════════════════════════════════════════════════════════

/// Ce qu'un transfert de fichiers a donné.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RapportFichiers {
    /// Déposés sur Drive pendant ce transfert.
    pub envoyes: usize,
    /// Déjà sur Drive, identiques : rien à faire.
    pub deja_la: usize,
    /// Récupérés et rangés dans la bibliothèque.
    pub recus: usize,
    /// Récupérés, mais déjà présents sous un autre nom : non gardés.
    pub doublons: usize,
    /// Manquants ici, mais que l'autre appareil n'a pas encore déposés.
    pub absents: usize,
    pub echecs: usize,
    /// Arrêté à la demande avant la fin.
    pub interrompu: bool,
    pub premiere_erreur: Option<String>,
}

impl RapportFichiers {
    fn noter_echec(&mut self, erreur: OnzerError) {
        self.echecs += 1;
        if self.premiere_erreur.is_none() {
            self.premiere_erreur = Some(erreur.to_string());
        }
    }
}

static EN_COURS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ARRET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tient le droit de transférer ; le rend en disparaissant, même sur erreur.
struct Garde;

impl Drop for Garde {
    fn drop(&mut self) {
        EN_COURS.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Un transfert à la fois.
///
/// Deux transferts simultanés se disputeraient la connexion, et un envoi
/// lancé deux fois déposerait deux fois les mêmes fichiers avant que
/// l'inventaire de l'un ne voie ceux de l'autre.
fn prendre_la_main() -> Result<Garde> {
    use std::sync::atomic::Ordering;
    if EN_COURS
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(OnzerError::Invalid("un transfert est déjà en cours.".to_string()));
    }
    ARRET.store(false, Ordering::SeqCst);
    Ok(Garde)
}

/// Demande l'arrêt du transfert en cours, après le morceau en train de passer.
pub fn arreter_le_transfert() {
    ARRET.store(true, std::sync::atomic::Ordering::SeqCst);
}

fn arret_demande() -> bool {
    ARRET.load(std::sync::atomic::Ordering::SeqCst)
}

/// Les erreurs après lesquelles insister ne sert à rien.
///
/// Un Drive plein, une connexion expirée : le morceau suivant échouera pour la
/// même raison. Continuer transformerait une explication en quatre mille.
fn erreur_definitive(erreur: &OnzerError) -> bool {
    match erreur {
        OnzerError::Invalid(message) => {
            message == oauth::EXPIREE
                || message == api::NON_RECONNU
                || message.contains("Drive est plein")
        }
        _ => false,
    }
}

fn exiger_la_bibliotheque(paths: &PathResolver) -> Result<()> {
    if paths.is_library_online() {
        Ok(())
    } else {
        Err(OnzerError::Invalid(
            "bibliothèque hors ligne : branche le disque où vit ta musique.".to_string(),
        ))
    }
}

/// Ce qu'un envoi dépose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Etendue {
    /// Seulement ce qui manque aux autres appareils : ce que fait chaque
    /// synchronisation, en quelques secondes ou minutes.
    Attendus,
    /// Toute la bibliothèque — le miroir complet, des heures au premier envoi.
    Tout,
}

/// Dépose sur Drive les morceaux qu'il n'a pas encore, ou plus dans leur
/// version actuelle.
///
/// `avancer(fait, total, titre)` est appelé avant chaque morceau, puis une
/// dernière fois à la fin.
/// Remet en base la taille réelle des fichiers qui en ont changé.
///
/// Sans gravité si elle échoue : la comparaison avec Drive se fait déjà sur
/// la taille du disque. Corriger la base garde juste l'état annoncé aux autres
/// appareils (« ce que coûterait de récupérer ») exact.
async fn corriger_les_tailles(
    pool: &SqlitePool,
    morceaux: &[&crate::sync::fusion::MorceauSync],
    reelles: &std::collections::HashMap<String, i64>,
) {
    for morceau in morceaux {
        let Some(&reelle) = reelles.get(&morceau.chemin) else { continue };
        if reelle == morceau.taille {
            continue;
        }
        let resultat = sqlx::query(
            "UPDATE tracks SET file_size = ? WHERE relative_path = ? AND deleted_at IS NULL",
        )
        .bind(reelle)
        .bind(&morceau.chemin)
        .execute(pool)
        .await;
        if let Err(erreur) = resultat {
            tracing::warn!(chemin = %morceau.chemin, %erreur, "taille non corrigée en base");
        }
    }
}

pub async fn envoyer_les_morceaux(
    pool: &SqlitePool,
    paths: &PathResolver,
    etendue: Etendue,
    avancer: impl Fn(usize, usize, &str),
) -> Result<RapportFichiers> {
    let _garde = prendre_la_main()?;
    exiger_la_bibliotheque(paths)?;

    let jeton = connexion::jeton().await?;
    let racine = api::dossier(&jeton, RACINE, None).await?;
    let dossier = api::dossier(&jeton, fichiers::DOSSIER, Some(&racine)).await?;
    let dossier_etat = api::dossier(&jeton, DOSSIER_ETAT, Some(&racine)).await?;

    let local = etat::lire(pool, None).await?;
    let deposes = fichiers::inventaire(&jeton, &dossier).await?;

    // # Pourquoi ce qui manque aux autres passe en premier
    //
    // Le premier envoi d'une bibliothèque entière dure des heures. Dans
    // l'ordre alphabétique, les quarante morceaux que le téléphone attend
    // pourraient arriver en dernier. Ceux-là d'abord : l'envoi devient utile
    // dès les premières minutes, et le reste suit.
    let alias = etat::alias(pool).await?;
    let le_mien = nom_de_fichier(&local.appareil);
    let mut attendus = std::collections::HashSet::new();
    for distant in etats_distants(&jeton, &dossier_etat, &le_mien, &local.appareil).await? {
        for manquant in fusionner(&distant, &local, &alias, &Portee::default()).manquants {
            attendus.insert(manquant.chemin);
        }
    }

    let candidats: Vec<_> = local
        .morceaux
        .iter()
        .filter(|m| m.disponible)
        .filter(|m| etendue == Etendue::Tout || attendus.contains(&m.chemin))
        .collect();

    // # La taille du disque, pas celle de la base
    //
    // Onzer réécrit les tags d'un fichier après l'import (paroles, pochette,
    // album) : sa taille change, et la base gardait l'ancienne. La
    // comparaison avec Drive échouait donc pour toujours — le vrai fichier
    // partait, Drive notait sa vraie taille, et au tour suivant l'ancienne
    // taille de la base ne correspondait toujours pas : les mêmes morceaux
    // repartaient à chaque synchronisation, sans fin.
    //
    // On mesure donc le fichier lui-même, et l'on corrige la base au passage.
    let chemins: Vec<(String, Option<std::path::PathBuf>)> = candidats
        .iter()
        .map(|m| (m.chemin.clone(), paths.resolve(&m.chemin).ok()))
        .collect();
    let tailles_reelles: std::collections::HashMap<String, i64> =
        tokio::task::spawn_blocking(move || {
            chemins
                .into_iter()
                .filter_map(|(chemin, fichier)| {
                    let taille = std::fs::metadata(fichier?).ok()?.len();
                    Some((chemin, i64::try_from(taille).ok()?))
                })
                .collect()
        })
        .await
        .map_err(|e| OnzerError::Invalid(format!("mesure des fichiers interrompue : {e}")))?;
    corriger_les_tailles(pool, &candidats, &tailles_reelles).await;

    let mut rapport = RapportFichiers::default();
    let mut a_envoyer = Vec::new();
    for morceau in candidats {
        let taille = tailles_reelles.get(&morceau.chemin).copied().unwrap_or(morceau.taille);
        match deposes.get(&fichiers::cle(&morceau.chemin)) {
            // Même taille : le même fichier. Une taille inconnue d'un côté ne
            // justifie pas de tout renvoyer.
            Some(depose) if depose.taille == taille || taille == 0 => {
                rapport.deja_la += 1;
            }
            depose => a_envoyer.push((morceau, depose.map(|d| d.id.clone()))),
        }
    }

    // `sort_by_key` est stable : à attente égale, l'ordre de la bibliothèque
    // est gardé.
    a_envoyer.sort_by_key(|(morceau, _)| !attendus.contains(&morceau.chemin));

    // # Pourquoi plusieurs envois à la fois
    //
    // Chaque morceau coûte deux allers-retours vers Google — ouvrir la session,
    // verser le contenu — et un MP3 passe en un dixième de seconde sur une
    // bonne ligne. Un à la fois, la ligne attend plus qu'elle ne transmet :
    // l'envoi plafonnait au quart du débit. Pendant qu'un morceau attend sa
    // réponse, les autres occupent la ligne. Au-delà de quatre, Google
    // commence à ralentir les requêtes d'une même application.
    const EN_PARALLELE: usize = 4;

    let total = a_envoyer.len();
    let mut file = a_envoyer
        .into_iter()
        .map(|(morceau, existant)| (morceau.chemin.clone(), morceau.titre.clone(), existant));
    let mut taches = tokio::task::JoinSet::new();
    let mut fait = 0;
    let mut stop = false;
    avancer(0, total, "");

    loop {
        while !stop && taches.len() < EN_PARALLELE {
            if arret_demande() {
                rapport.interrompu = true;
                stop = true;
                break;
            }
            let Some((chemin, titre, existant)) = file.next() else {
                break;
            };
            let fichier = match paths.resolve(&chemin) {
                Ok(fichier) => fichier,
                Err(erreur) => {
                    fait += 1;
                    rapport.noter_echec(erreur);
                    continue;
                }
            };
            let dossier = dossier.clone();
            taches.spawn(async move {
                // Redemandé à chaque morceau : un premier envoi dure des
                // heures, bien plus que l'heure de validité d'un jeton.
                // `jeton()` rend celui qu'il garde tant qu'il vaut.
                let resultat = async {
                    let jeton = connexion::jeton().await?;
                    fichiers::envoyer(&jeton, &dossier, &fichier, &chemin, existant.as_deref()).await
                }
                .await;
                (chemin, titre, resultat)
            });
        }

        // Plus rien en route et plus rien à lancer : c'est fini.
        let Some(termine) = taches.join_next().await else {
            break;
        };
        fait += 1;

        match termine {
            Ok((_, titre, Ok(()))) => {
                rapport.envoyes += 1;
                avancer(fait, total, &titre);
            }
            Ok((chemin, titre, Err(erreur))) => {
                tracing::warn!(%chemin, %erreur, "morceau non déposé sur Drive");
                // Drive plein, connexion expirée : on laisse finir ce qui est
                // en route, mais on n'en lance plus.
                if erreur_definitive(&erreur) {
                    stop = true;
                }
                rapport.noter_echec(erreur);
                avancer(fait, total, &titre);
            }
            Err(panique) => {
                rapport.noter_echec(OnzerError::Invalid(format!("envoi interrompu : {panique}")));
            }
        }
    }

    avancer(total, total, "");
    tracing::info!(
        envoyes = rapport.envoyes,
        deja_la = rapport.deja_la,
        echecs = rapport.echecs,
        "envoi des morceaux vers Drive"
    );
    Ok(rapport)
}

/// Récupère depuis Drive les morceaux que les autres appareils ont et pas nous.
///
/// La portée s'applique comme à la synchronisation : avec « un artiste », seuls
/// ses morceaux descendent.
pub async fn recuperer_les_manquants(
    pool: &SqlitePool,
    paths: &PathResolver,
    lecture: Option<LectureSync>,
    portee: &Portee,
    avancer: impl Fn(usize, usize, &str),
) -> Result<RapportFichiers> {
    let _garde = prendre_la_main()?;
    exiger_la_bibliotheque(paths)?;

    let jeton = connexion::jeton().await?;
    let racine = api::dossier(&jeton, RACINE, None).await?;
    let dossier_etat = api::dossier(&jeton, DOSSIER_ETAT, Some(&racine)).await?;
    let dossier = api::dossier(&jeton, fichiers::DOSSIER, Some(&racine)).await?;

    let local = etat::lire(pool, lecture).await?;
    let le_mien = nom_de_fichier(&local.appareil);
    let alias = etat::alias(pool).await?;

    // Deux autres appareils peuvent annoncer le même morceau : on ne le
    // télécharge qu'une fois.
    let mut vus = std::collections::HashSet::new();
    let mut manquants = Vec::new();
    for distant in etats_distants(&jeton, &dossier_etat, &le_mien, &local.appareil).await? {
        for manquant in fusionner(&local, &distant, &alias, portee).manquants {
            if vus.insert(manquant.chemin.clone()) {
                manquants.push(manquant);
            }
        }
    }

    let deposes = fichiers::inventaire(&jeton, &dossier).await?;
    let mut rapport = RapportFichiers::default();

    let total = manquants.len();
    for (fait, manquant) in manquants.iter().enumerate() {
        if arret_demande() {
            rapport.interrompu = true;
            break;
        }
        avancer(fait, total, &manquant.titre);

        let Some(depose) = deposes.get(&fichiers::cle(&manquant.chemin)) else {
            rapport.absents += 1;
            continue;
        };

        let reception = async {
            let jeton = connexion::jeton().await?;
            let octets = api::lire(&jeton, &depose.id).await?;
            crate::sync::client::ranger_un_fichier_recu(pool, paths, &manquant.chemin, &octets).await
        };

        use crate::library::importer::ImportOutcome;
        match reception.await {
            Ok(ImportOutcome::Imported { .. }) | Ok(ImportOutcome::Restored { .. }) => {
                rapport.recus += 1;
            }
            Ok(ImportOutcome::Duplicate { .. }) => rapport.doublons += 1,
            Err(erreur) => {
                tracing::warn!(chemin = %manquant.chemin, %erreur, "morceau non récupéré de Drive");
                let definitive = erreur_definitive(&erreur);
                rapport.noter_echec(erreur);
                if definitive {
                    break;
                }
            }
        }
    }

    avancer(total, total, "");
    tracing::info!(
        recus = rapport.recus,
        absents = rapport.absents,
        echecs = rapport.echecs,
        "récupération des morceaux depuis Drive"
    );
    Ok(rapport)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn un_seul_transfert_a_la_fois() {
        let premiere = prendre_la_main().expect("la première passe");
        assert!(prendre_la_main().is_err(), "la seconde doit attendre");
        drop(premiere);
        assert!(prendre_la_main().is_ok(), "rendue en disparaissant");
    }

    #[test]
    fn insister_est_inutile_apres_certaines_erreurs() {
        assert!(erreur_definitive(&OnzerError::Invalid(oauth::EXPIREE.to_string())));
        assert!(erreur_definitive(&OnzerError::Invalid("ton Google Drive est plein.".to_string())));
        assert!(!erreur_definitive(&OnzerError::Invalid("fichier introuvable".to_string())));
    }

    #[test]
    fn le_nom_de_fichier_est_lisible_et_stable() {
        let mac = nom_de_fichier("MacBook Air de Carlos");
        assert!(mac.starts_with("macbook-air-de-carlos-") && mac.ends_with(".json"), "{mac}");
        // Le même nom donne toujours le même fichier : c'est ce qui fait qu'on
        // remplace le sien au lieu d'en ajouter un à chaque fois.
        assert_eq!(mac, nom_de_fichier("MacBook Air de Carlos"));

        assert!(nom_de_fichier("Téléphone").starts_with("telephone-"));
        assert!(nom_de_fichier("L'iPad  de  Zoé!").starts_with("l-ipad-de-zoe-"));
    }

    #[test]
    fn deux_noms_sans_lettres_latines_ne_se_confondent_pas() {
        let un = nom_de_fichier("Телефон");
        let deux = nom_de_fichier("Ноутбук");
        assert!(un.starts_with("appareil-"), "{un}");
        assert_ne!(un, deux);
    }
}
