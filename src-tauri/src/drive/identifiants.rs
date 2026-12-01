//! Les identifiants OAuth d'Onzer auprès de Google.
//!
//! # Pourquoi ils n'apparaissent nulle part dans le dépôt
//!
//! Le dépôt est public. Les identifiants vivent dans un fichier à côté du
//! projet — `Onzer(Android)/google-oauth.env`, avec la clé de signature — et
//! le script de compilation les injecte dans le binaire (voir `build.rs`).
//!
//! Une version compilée sans ce fichier fonctionne entièrement : seule la
//! connexion à Google répond qu'elle n'est pas configurée. Onzer reste hors
//! ligne par défaut, et cette absence ne doit rien casser d'autre.
//!
//! # Pourquoi le secret finit quand même dans l'application
//!
//! Une application installée ne peut pas garder un secret : quiconque possède
//! le binaire peut l'en extraire. Google le sait et ne traite pas ce « secret »
//! d'application de bureau comme confidentiel — la sécurité de l'échange repose
//! sur PKCE (voir `oauth.rs`). Le tenir hors du dépôt évite seulement de le
//! publier pour rien.

use crate::core::{OnzerError, Result};

/// Ce qu'il faut pour parler à Google depuis le Mac.
#[derive(Debug, Clone, Copy)]
pub struct Identifiants {
    pub client_id: &'static str,
    pub client_secret: &'static str,
}

/// Les identifiants du bureau, s'ils ont été fournis à la compilation.
pub fn bureau() -> Option<Identifiants> {
    let client_id = option_env!("ONZER_GOOGLE_CLIENT_ID_MAC")?;
    let client_secret = option_env!("ONZER_GOOGLE_CLIENT_SECRET_MAC")?;

    // Une variable présente mais vide vaut une variable absente : un fichier
    // `.env` dont on n'a rempli que la moitié ne doit pas produire une
    // connexion qui échoue plus loin, avec un message de Google incompréhensible.
    if client_id.is_empty() || client_secret.is_empty() {
        return None;
    }

    Some(Identifiants {
        client_id,
        client_secret,
    })
}

/// Comme `bureau`, mais en erreur lisible quand ils manquent.
pub fn exiger_bureau() -> Result<Identifiants> {
    bureau().ok_or_else(|| {
        OnzerError::Invalid(
            "la connexion à Google n'est pas configurée dans cette version d'Onzer".to_string(),
        )
    })
}
