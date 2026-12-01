//! Où garder la connexion à Google entre deux lancements.
//!
//! # Pourquoi le Trousseau, et pas la base
//!
//! Le jeton de rafraîchissement ouvre le Drive à qui le possède, sans mot de
//! passe et sans limite de temps. La base SQLite, elle, est un fichier ordinaire
//! que n'importe quel programme lancé par l'utilisateur peut lire, et qu'une
//! sauvegarde emporte partout. Le Trousseau de macOS le chiffre, le lie à
//! l'application qui l'a déposé, et le système demande l'autorisation avant de
//! le confier à une autre.
//!
//! Sur Android, ce rôle reviendra au Keystore, par le pont natif : ce module
//! n'y est pas compilé.

use serde::{Deserialize, Serialize};

use crate::core::{OnzerError, Result};

const SERVICE: &str = "com.loogatoxx.onzer.google-drive";
const COMPTE: &str = "connexion";

/// Ce qui survit au redémarrage.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Connexion {
    pub rafraichissement: String,
    /// L'adresse du compte, pour l'afficher sans interroger Google à chaque
    /// ouverture de l'écran.
    pub compte: Option<String>,
}

fn entree() -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, COMPTE)
        .map_err(|e| OnzerError::Invalid(format!("Trousseau inaccessible : {e}")))
}

/// La connexion enregistrée, s'il y en a une.
pub fn lire() -> Result<Option<Connexion>> {
    match entree()?.get_password() {
        Ok(texte) => serde_json::from_str(&texte)
            .map(Some)
            .map_err(|e| OnzerError::Invalid(format!("connexion enregistrée illisible : {e}"))),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(OnzerError::Invalid(format!("Trousseau illisible : {e}"))),
    }
}

pub fn ecrire(connexion: &Connexion) -> Result<()> {
    let texte = serde_json::to_string(connexion)
        .map_err(|e| OnzerError::Invalid(format!("connexion impossible à enregistrer : {e}")))?;
    entree()?
        .set_password(&texte)
        .map_err(|e| OnzerError::Invalid(format!("Trousseau en écriture : {e}")))
}

/// Oublie la connexion. Sans effet s'il n'y en avait pas.
pub fn effacer() -> Result<()> {
    match entree()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(OnzerError::Invalid(format!("Trousseau en effacement : {e}"))),
    }
}
