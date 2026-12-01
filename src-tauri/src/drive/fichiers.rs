//! Les fichiers audio, sur Drive.
//!
//! # Comment un fichier est retrouvé
//!
//! Chaque morceau déposé porte, dans ses propriétés privées d'application, une
//! **clé** : l'empreinte de son chemin dans la bibliothèque de l'appareil qui
//! l'a déposé. C'est par ce chemin que la fusion désigne un morceau manquant
//! (`Manquant::chemin`) ; retrouver le fichier revient donc à recalculer la clé.
//!
//! # Pourquoi une empreinte, et pas le chemin lui-même
//!
//! Drive limite une propriété à 124 octets, clé et valeur comprises. Un chemin
//! comme « Artiste/2019 - Un album au titre long/12 - Un titre encore plus
//! long.flac » les dépasse. L'empreinte tient en 32 caractères, quelle que
//! soit la longueur ; le chemin complet reste lisible dans la description.
//!
//! # Pourquoi un dossier à plat
//!
//! Recréer l'arborescence Artiste/Album sur Drive coûterait une requête par
//! dossier — mille cinq cents au premier envoi — pour un rangement que personne
//! ne consulte : Onzer retrouve ses fichiers par leur clé. Le nom donné à chaque
//! fichier reste lisible, pour qui ouvre le dossier dans Drive.

use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;

use super::oauth::encoder;
use crate::core::{OnzerError, Result};

/// Le sous-dossier de `Onzer/` qui porte les fichiers audio.
pub const DOSSIER: &str = "bibliotheque";

const FICHIERS: &str = "https://www.googleapis.com/drive/v3/files";
const ENVOI: &str = "https://www.googleapis.com/upload/drive/v3/files";

/// La propriété qui porte la clé d'un morceau.
const PROPRIETE: &str = "onzerCle";

/// Ce que Drive possède déjà d'un morceau.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Depose {
    pub id: String,
    pub taille: i64,
}

/// La clé d'un morceau, d'après son chemin dans la bibliothèque.
pub fn cle(chemin: &str) -> String {
    blake3::hash(chemin.as_bytes()).to_hex().as_str()[..32].to_string()
}

/// Le nom affiché dans Drive : le chemin, aplati.
///
/// « 21 Savage/2016 - Savage Mode/05 - Bad Guy.mp3 » devient
/// « 21 Savage — 2016 - Savage Mode — 05 - Bad Guy.mp3 » : les fichiers se
/// rangent par artiste puis par album dans la liste de Drive, sans dossiers.
pub fn nom_lisible(chemin: &str) -> String {
    chemin
        .split(['/', '\\'])
        .filter(|morceau| !morceau.is_empty())
        .collect::<Vec<_>>()
        .join(" — ")
}

/// Le type déclaré à Drive, d'après l'extension.
///
/// Sans lui, Drive devine — et devine souvent `application/octet-stream`, ce
/// qui lui interdit d'offrir l'écoute dans son propre lecteur.
pub fn type_mime(chemin: &str) -> &'static str {
    let extension = Path::new(chemin)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match extension.as_str() {
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "m4a" | "mp4" | "aac" => "audio/mp4",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "aif" | "aiff" => "audio/aiff",
        _ => "application/octet-stream",
    }
}

/// Le client partagé du module (voir `drive::http`).
fn client() -> Result<reqwest::Client> {
    super::http()
}

fn reseau(e: reqwest::Error) -> OnzerError {
    OnzerError::Invalid(format!("Google Drive injoignable : {}", super::api::causes(&e)))
}

async fn verifier(reponse: reqwest::Response) -> Result<reqwest::Response> {
    if reponse.status().is_success() {
        return Ok(reponse);
    }
    let statut = reponse.status();
    let detail = reponse.text().await.unwrap_or_default();
    Err(OnzerError::Invalid(match statut.as_u16() {
        401 => super::api::NON_RECONNU.to_string(),
        403 if detail.contains("storageQuotaExceeded") => "ton Google Drive est plein.".to_string(),
        _ => format!("Google Drive a répondu {statut} : {detail}"),
    }))
}

/// Tout ce que le dossier contient déjà, par clé.
///
/// # Pourquoi tout lire d'un coup
///
/// Demander « ce morceau est-il là ? » quatre mille fois coûterait quatre mille
/// requêtes. Lister le dossier par pages de mille en coûte quatre, et la
/// réponse tient en mémoire sans peine.
pub async fn inventaire(jeton: &str, dossier: &str) -> Result<HashMap<String, Depose>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Page {
        #[serde(default)]
        files: Vec<Fiche>,
        next_page_token: Option<String>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Fiche {
        id: String,
        size: Option<String>,
        #[serde(default)]
        app_properties: HashMap<String, String>,
    }

    let requete = encoder(&format!("'{dossier}' in parents and trashed = false"));
    let mut deposes = HashMap::new();
    let mut suite: Option<String> = None;

    loop {
        let mut url = format!(
            "{FICHIERS}?q={requete}&pageSize=1000&spaces=drive\
             &fields=nextPageToken,files(id,size,appProperties)"
        );
        if let Some(jeton_page) = &suite {
            url.push_str(&format!("&pageToken={}", encoder(jeton_page)));
        }

        let page: Page = verifier(client()?.get(url).bearer_auth(jeton).send().await.map_err(reseau)?)
            .await?
            .json()
            .await
            .map_err(|e| OnzerError::Invalid(format!("inventaire Drive illisible : {e}")))?;

        for fiche in page.files {
            if let Some(cle) = fiche.app_properties.get(PROPRIETE) {
                deposes.insert(
                    cle.clone(),
                    Depose {
                        id: fiche.id,
                        taille: fiche.size.and_then(|t| t.parse().ok()).unwrap_or(0),
                    },
                );
            }
        }

        match page.next_page_token {
            Some(jeton_page) => suite = Some(jeton_page),
            None => return Ok(deposes),
        }
    }
}

/// Dépose un fichier, ou remplace celui qui porte déjà sa clé.
///
/// # Pourquoi l'envoi « reprenable »
///
/// L'envoi simple de Drive est réservé aux fichiers de cinq mégaoctets au plus ;
/// un FLAC en pèse trente. L'envoi reprenable se fait en deux temps : on
/// annonce le fichier et ses propriétés, Drive rend une adresse de session, et
/// le contenu y est versé.
///
/// # Pourquoi remplacer plutôt qu'ajouter
///
/// Onzer réécrit parfois les tags d'un fichier après l'avoir identifié : sa
/// taille change, son chemin non. Ajouter un second fichier laisserait Drive
/// garder les deux ; remplacer le contenu sous le même identifiant le tient à
/// jour sans doublon.
pub async fn envoyer(
    jeton: &str,
    dossier: &str,
    fichier: &Path,
    chemin: &str,
    existant: Option<&str>,
) -> Result<()> {
    let contenu = tokio::fs::read(fichier).await.map_err(OnzerError::Io)?;
    let mime = type_mime(chemin);

    let (methode, url, metadonnees) = match existant {
        Some(id) => (
            reqwest::Method::PATCH,
            format!("{ENVOI}/{id}?uploadType=resumable"),
            // Le dossier ne se redéclare pas en remplacement : Drive refuse
            // `parents` dans une mise à jour.
            serde_json::json!({ "name": nom_lisible(chemin), "description": chemin }),
        ),
        None => (
            reqwest::Method::POST,
            format!("{ENVOI}?uploadType=resumable"),
            serde_json::json!({
                "name": nom_lisible(chemin),
                "parents": [dossier],
                "mimeType": mime,
                "description": chemin,
                "appProperties": { PROPRIETE: cle(chemin) },
            }),
        ),
    };

    let session = verifier(
        client()?
            .request(methode, url)
            .bearer_auth(jeton)
            .header("X-Upload-Content-Type", mime)
            .header("X-Upload-Content-Length", contenu.len().to_string())
            .json(&metadonnees)
            .send()
            .await
            .map_err(reseau)?,
    )
    .await?
    .headers()
    .get("location")
    .and_then(|v| v.to_str().ok())
    .map(str::to_string)
    .ok_or_else(|| OnzerError::Invalid("Drive n'a pas ouvert de session d'envoi".to_string()))?;

    verifier(
        client()?
            .put(session)
            .header("Content-Type", mime)
            .body(contenu)
            .send()
            .await
            .map_err(reseau)?,
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_cle_est_courte_stable_et_propre_a_chaque_chemin() {
        let un = cle("21 Savage/2016 - Savage Mode/05 - Bad Guy.mp3");
        assert_eq!(un.len(), 32);
        assert_eq!(un, cle("21 Savage/2016 - Savage Mode/05 - Bad Guy.mp3"));
        assert_ne!(un, cle("21 Savage/2016 - Savage Mode/06 - X.mp3"));
        // Toujours sous la limite de Drive, même pour un chemin démesuré.
        let long = "a/".repeat(200) + "fin.flac";
        assert!(PROPRIETE.len() + cle(&long).len() <= 124);
    }

    #[test]
    fn le_nom_lisible_aplatit_le_chemin() {
        assert_eq!(
            nom_lisible("21 Savage/2016 - Savage Mode/05 - Bad Guy.mp3"),
            "21 Savage — 2016 - Savage Mode — 05 - Bad Guy.mp3"
        );
        assert_eq!(nom_lisible("seul.mp3"), "seul.mp3");
    }

    #[test]
    fn le_type_suit_l_extension_sans_tenir_compte_de_la_casse() {
        assert_eq!(type_mime("a/b.MP3"), "audio/mpeg");
        assert_eq!(type_mime("a/b.flac"), "audio/flac");
        assert_eq!(type_mime("a/b.m4a"), "audio/mp4");
        assert_eq!(type_mime("a/b.inconnu"), "application/octet-stream");
    }
}
