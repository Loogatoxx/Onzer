//! Les quelques appels à l'API Google Drive dont Onzer a besoin.
//!
//! # Pourquoi pas une bibliothèque cliente
//!
//! Il en faut six : trouver, créer un dossier, lister, déposer, lire, et le
//! nom du compte. Les bibliothèques Drive pour Rust génèrent des centaines de
//! types pour des milliers d'appels, et tirent leur propre pile HTTP — celle
//! d'Onzer (`reqwest` sous `rustls`) est déjà là et déjà réglée pour Android.
//!
//! # Ce que le droit `drive.file` change ici
//!
//! Onzer ne voit **que** ce qu'il a créé. Chercher un dossier « Onzer » ne
//! risque donc pas de tomber sur un dossier homonyme que l'utilisateur aurait
//! fait lui-même : celui-là, l'API ne le montre tout simplement pas.


use serde::Deserialize;

use super::oauth::encoder;
use crate::core::{OnzerError, Result};

const FICHIERS: &str = "https://www.googleapis.com/drive/v3/files";
const ENVOI: &str = "https://www.googleapis.com/upload/drive/v3/files";
const COMPTE: &str = "https://www.googleapis.com/drive/v3/about";
const TYPE_DOSSIER: &str = "application/vnd.google-apps.folder";

/// Ce que dit un refus 401 : le jeton d'accès ne vaut plus rien.
pub const NON_RECONNU: &str = "Google ne reconnaît plus la connexion. Réessaie.";

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Fichier {
    pub id: String,
    pub name: String,
}

#[derive(Deserialize)]
struct Liste {
    #[serde(default)]
    files: Vec<Fichier>,
}

/// Le client partagé du module (voir `drive::http`).
fn client() -> Result<reqwest::Client> {
    super::http()
}

/// Transforme une réponse en erreur lisible quand elle n'est pas un succès.
async fn verifier(reponse: reqwest::Response) -> Result<reqwest::Response> {
    if reponse.status().is_success() {
        return Ok(reponse);
    }
    let statut = reponse.status();
    let detail = reponse.text().await.unwrap_or_default();
    Err(OnzerError::Invalid(match statut.as_u16() {
        401 => NON_RECONNU.to_string(),
        403 if detail.contains("storageQuotaExceeded") => {
            "ton Google Drive est plein.".to_string()
        }
        _ => format!("Google Drive a répondu {statut} : {detail}"),
    }))
}

fn reseau(e: reqwest::Error) -> OnzerError {
    OnzerError::Invalid(format!("Google Drive injoignable : {}", causes(&e)))
}

/// Une erreur et toutes ses causes, de la plus générale à la plus précise.
///
/// # Pourquoi
///
/// `reqwest` n'affiche que sa couche : « error sending request for url ». La
/// cause réelle — un certificat refusé, un nom introuvable, un délai dépassé —
/// est trois niveaux plus bas. Sur le téléphone elle n'était lisible que dans
/// les journaux du système ; l'afficher ici la met sous les yeux de qui essaie.
pub fn causes(erreur: &dyn std::error::Error) -> String {
    let mut texte = erreur.to_string();
    let mut courante = erreur.source();
    while let Some(cause) = courante {
        let morceau = cause.to_string();
        if !texte.contains(&morceau) {
            texte.push_str(" → ");
            texte.push_str(&morceau);
        }
        courante = cause.source();
    }
    texte
}

/// Échappe un nom pour l'insérer dans une requête de recherche Drive.
///
/// La syntaxe délimite les chaînes par des apostrophes : un titre comme
/// « L'amour » casserait la requête — ou pire, la ferait chercher autre chose.
fn echapper(nom: &str) -> String {
    nom.replace('\\', "\\\\").replace('\'', "\\'")
}

/// La requête qui retrouve un élément par son nom, dans un dossier donné.
pub fn requete_nom(nom: &str, parent: Option<&str>, dossier: bool) -> String {
    let mut clauses = vec![
        format!("name = '{}'", echapper(nom)),
        "trashed = false".to_string(),
    ];
    if dossier {
        clauses.push(format!("mimeType = '{TYPE_DOSSIER}'"));
    } else {
        clauses.push(format!("mimeType != '{TYPE_DOSSIER}'"));
    }
    if let Some(parent) = parent {
        clauses.push(format!("'{}' in parents", echapper(parent)));
    }
    clauses.join(" and ")
}

async fn chercher(jeton: &str, requete: &str) -> Result<Vec<Fichier>> {
    let url = format!(
        "{FICHIERS}?q={}&fields=files(id,name)&pageSize=100&spaces=drive",
        encoder(requete)
    );
    let reponse = verifier(client()?.get(url).bearer_auth(jeton).send().await.map_err(reseau)?).await?;
    Ok(reponse
        .json::<Liste>()
        .await
        .map_err(|e| OnzerError::Invalid(format!("liste Drive illisible : {e}")))?
        .files)
}

/// L'adresse du compte connecté.
pub async fn compte(jeton: &str) -> Result<Option<String>> {
    #[derive(Deserialize)]
    struct Apropos {
        user: Option<Utilisateur>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Utilisateur {
        email_address: Option<String>,
    }

    let url = format!("{COMPTE}?fields=user(emailAddress)");
    let reponse = verifier(client()?.get(url).bearer_auth(jeton).send().await.map_err(reseau)?).await?;
    let apropos: Apropos = reponse
        .json()
        .await
        .map_err(|e| OnzerError::Invalid(format!("compte illisible : {e}")))?;
    Ok(apropos.user.and_then(|u| u.email_address))
}

/// Trouve un dossier, ou le crée s'il n'existe pas.
pub async fn dossier(jeton: &str, nom: &str, parent: Option<&str>) -> Result<String> {
    if let Some(existant) = chercher(jeton, &requete_nom(nom, parent, true)).await?.into_iter().next() {
        return Ok(existant.id);
    }

    let mut metadonnees = serde_json::json!({ "name": nom, "mimeType": TYPE_DOSSIER });
    if let Some(parent) = parent {
        metadonnees["parents"] = serde_json::json!([parent]);
    }

    let reponse = verifier(
        client()?
            .post(format!("{FICHIERS}?fields=id,name"))
            .bearer_auth(jeton)
            .json(&metadonnees)
            .send()
            .await
            .map_err(reseau)?,
    )
    .await?;
    Ok(reponse
        .json::<Fichier>()
        .await
        .map_err(|e| OnzerError::Invalid(format!("dossier Drive illisible : {e}")))?
        .id)
}

/// Les fichiers (pas les dossiers) d'un dossier.
pub async fn lister(jeton: &str, parent: &str) -> Result<Vec<Fichier>> {
    let requete = format!(
        "'{}' in parents and trashed = false and mimeType != '{TYPE_DOSSIER}'",
        echapper(parent)
    );
    chercher(jeton, &requete).await
}

/// Dépose un fichier, en remplaçant celui du même nom s'il existe.
///
/// # Pourquoi remplacer plutôt qu'ajouter
///
/// Drive accepte deux fichiers du même nom dans un dossier. Ajouter à chaque
/// synchronisation laisserait s'empiler des `mac.json` dont personne ne saurait
/// lequel est le bon. Le contenu change, l'identifiant reste.
pub async fn deposer(jeton: &str, parent: &str, nom: &str, contenu: Vec<u8>, type_mime: &str) -> Result<()> {
    let id = match chercher(jeton, &requete_nom(nom, Some(parent), false)).await?.into_iter().next() {
        Some(existant) => existant.id,
        None => {
            // Créer d'abord la fiche, vide, puis y verser le contenu : deux
            // requêtes simples plutôt qu'un corps `multipart/related` à
            // assembler à la main.
            let reponse = verifier(
                client()?
                    .post(format!("{FICHIERS}?fields=id,name"))
                    .bearer_auth(jeton)
                    .json(&serde_json::json!({ "name": nom, "parents": [parent], "mimeType": type_mime }))
                    .send()
                    .await
                    .map_err(reseau)?,
            )
            .await?;
            reponse
                .json::<Fichier>()
                .await
                .map_err(|e| OnzerError::Invalid(format!("fichier Drive illisible : {e}")))?
                .id
        }
    };

    verifier(
        client()?
            .patch(format!("{ENVOI}/{id}?uploadType=media"))
            .bearer_auth(jeton)
            .header("Content-Type", type_mime)
            .body(contenu)
            .send()
            .await
            .map_err(reseau)?,
    )
    .await?;
    Ok(())
}

/// Le contenu d'un fichier.
pub async fn lire(jeton: &str, id: &str) -> Result<Vec<u8>> {
    let reponse = verifier(
        client()?
            .get(format!("{FICHIERS}/{id}?alt=media"))
            .bearer_auth(jeton)
            .send()
            .await
            .map_err(reseau)?,
    )
    .await?;
    Ok(reponse.bytes().await.map_err(reseau)?.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_apostrophe_ne_casse_pas_la_requete() {
        let requete = requete_nom("L'amour", Some("racine"), false);
        assert!(requete.contains(r"name = 'L\'amour'"), "{requete}");
        assert!(requete.contains("'racine' in parents"));
        assert!(requete.contains("mimeType != "));
    }

    #[test]
    fn un_dossier_se_cherche_comme_dossier() {
        let requete = requete_nom("Onzer", None, true);
        assert_eq!(
            requete,
            "name = 'Onzer' and trashed = false and mimeType = 'application/vnd.google-apps.folder'"
        );
    }
}
