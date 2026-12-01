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

pub mod api;
pub mod identifiants;
pub mod oauth;

#[cfg(target_os = "macos")]
mod jetons;

use serde::Serialize;
use sqlx::SqlitePool;

use crate::core::{OnzerError, Result};
use crate::sync::client::RapportSync;
use crate::sync::etat;
use crate::sync::fusion::{fusionner, EtatSync, LectureSync, Portee};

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

/// Ce qu'une synchronisation par Drive a donné, appareil par appareil.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RapportDrive {
    pub appareils: Vec<RapportSync>,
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

    pub async fn statut() -> Result<Statut> {
        let disponible = identifiants::bureau().is_some();
        let connexion = if disponible { bloquant(jetons::lire).await? } else { None };
        Ok(Statut {
            disponible,
            connecte: connexion.is_some(),
            compte: connexion.and_then(|c| c.compte),
        })
    }

    pub async fn connecter() -> Result<Statut> {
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

    pub async fn deconnecter() -> Result<Statut> {
        if let Some(connexion) = bloquant(jetons::lire).await? {
            // Révoquer d'abord : si Google est injoignable, on le dit, plutôt
            // que d'oublier localement un accès qui resterait ouvert là-bas.
            oauth::revoquer(&connexion.rafraichissement).await?;
        }
        bloquant(jetons::effacer).await?;
        oublier_acces().await;
        statut().await
    }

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

#[cfg(not(target_os = "macos"))]
mod connexion {
    use super::Statut;
    use crate::core::{OnzerError, Result};

    fn bientot() -> OnzerError {
        OnzerError::Invalid(
            "la synchronisation par Google Drive arrive bientôt sur cet appareil.".to_string(),
        )
    }

    pub async fn statut() -> Result<Statut> {
        Ok(Statut {
            disponible: false,
            connecte: false,
            compte: None,
        })
    }
    pub async fn connecter() -> Result<Statut> {
        Err(bientot())
    }
    pub async fn deconnecter() -> Result<Statut> {
        statut().await
    }
    pub async fn oublier_acces() {}
    pub async fn jeton() -> Result<String> {
        Err(bientot())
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

    for fichier in api::lister(&jeton, &dossier_etat).await? {
        if fichier.name == le_mien || !fichier.name.ends_with(".json") {
            continue;
        }

        let octets = api::lire(&jeton, &fichier.id).await?;
        let distant: EtatSync = match serde_json::from_slice(&octets) {
            Ok(distant) => distant,
            // Un fichier abîmé — envoi interrompu, version future du format —
            // ne doit pas empêcher de fusionner les autres.
            Err(erreur) => {
                tracing::warn!(fichier = %fichier.name, %erreur, "état Drive illisible, ignoré");
                continue;
            }
        };

        // Le même appareil sous un autre nom de fichier (renommé entre-temps) :
        // fusionner avec soi-même ne produirait que du bruit.
        if distant.appareil == local.appareil {
            continue;
        }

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

#[cfg(test)]
mod tests {
    use super::*;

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
