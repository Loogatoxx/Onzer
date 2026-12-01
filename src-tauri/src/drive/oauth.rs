//! Se connecter à Google depuis le Mac.
//!
//! # Le principe, en une phrase
//!
//! Onzer n'a jamais le mot de passe : il ouvre la page de Google dans le
//! navigateur, l'utilisateur y accepte, et Google renvoie le navigateur vers
//! un petit serveur qu'Onzer tient quelques minutes au plus sur `127.0.0.1`,
//! porteur d'un code à usage unique. Ce code s'échange contre des jetons.
//!
//! # Pourquoi PKCE
//!
//! *Proof Key for Code Exchange* : avant d'ouvrir la page, Onzer tire un secret
//! au hasard (le *vérificateur*) et n'en montre à Google que l'empreinte (le
//! *défi*). Au moment d'échanger le code, il présente le vérificateur lui-même.
//! Une autre application qui intercepterait le code au retour ne pourrait rien
//! en faire : elle n'a pas le vérificateur, qui n'a jamais quitté la mémoire
//! d'Onzer. C'est ce qui rend l'échange sûr malgré un « secret client » que
//! n'importe qui peut lire dans le binaire.
//!
//! # Pourquoi `127.0.0.1` et pas un schéma `onzer://`
//!
//! Google a retiré les redirections vers des schémas personnalisés pour les
//! applications de bureau. L'adresse de bouclage est la méthode qu'il
//! recommande : aucun autre ordinateur ne peut la joindre.

use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::identifiants::Identifiants;
use crate::core::{OnzerError, Result};

/// Le seul droit demandé : les fichiers qu'Onzer crée lui-même.
///
/// Ni les photos, ni les documents, ni le reste du Drive. Google le range dans
/// les droits « non sensibles », ce qui dispense l'application de son audit.
pub const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";

const AUTORISATION: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const JETON: &str = "https://oauth2.googleapis.com/token";
const REVOCATION: &str = "https://oauth2.googleapis.com/revoke";

/// Le temps laissé à l'utilisateur pour accepter dans son navigateur.
///
/// Assez pour retrouver le bon compte et lire l'écran de consentement ; pas
/// au point de laisser un port ouvert pendant une heure parce qu'on a fermé
/// l'onglet sans rien dire.
const PATIENCE: Duration = Duration::from_secs(300);

/// Le message d'une connexion que Google ne reconnaît plus.
///
/// Partagé avec `mod.rs`, qui l'utilise pour savoir quand oublier le jeton :
/// une connexion morte qui s'afficherait encore « connectée » ferait croire à
/// une synchronisation en panne.
pub const EXPIREE: &str = "la connexion à Google a expiré. Reconnecte-toi.";

/// Ce que Google rend après l'échange.
#[derive(Debug, Clone, Deserialize)]
pub struct Jetons {
    pub access_token: String,
    /// En secondes. Une heure, en pratique.
    pub expires_in: u64,
    /// Absent lors d'un simple rafraîchissement : on garde alors l'ancien.
    #[serde(default)]
    pub refresh_token: Option<String>,
}

/// Le vérificateur et son empreinte.
#[derive(Debug, Clone)]
pub struct Pkce {
    pub verificateur: String,
    pub defi: String,
}

impl Pkce {
    /// Tire un vérificateur neuf.
    ///
    /// Deux UUID v4 donnent 244 bits de hasard en 64 caractères hexadécimaux —
    /// des caractères que la norme autorise, dans la longueur qu'elle exige
    /// (43 à 128). Inutile d'ajouter une dépendance pour du hasard.
    pub fn nouveau() -> Self {
        let verificateur = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        Self::depuis(verificateur)
    }

    /// Calcule le défi d'un vérificateur donné : base64url(SHA-256).
    pub fn depuis(verificateur: String) -> Self {
        let empreinte = Sha256::digest(verificateur.as_bytes());
        Self {
            defi: base64url(&empreinte),
            verificateur,
        }
    }
}

/// base64 sans remplissage, avec `-` et `_` à la place de `+` et `/`.
///
/// La variante que les URL tolèrent : `+`, `/` et `=` y ont tous un sens.
pub fn base64url(octets: &[u8]) -> String {
    crate::library::artwork::encode_base64(octets)
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_")
}

/// Encode une valeur pour une URL ou un formulaire.
///
/// Écrit à la main parce que la fonctionnalité correspondante de `reqwest`
/// n'est pas activée dans ce projet, et qu'une vingtaine de lignes valent
/// mieux qu'une dépendance de plus pour encoder trois paramètres.
pub fn encoder(valeur: &str) -> String {
    let mut sortie = String::with_capacity(valeur.len());
    for octet in valeur.bytes() {
        match octet {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                sortie.push(octet as char);
            }
            _ => sortie.push_str(&format!("%{octet:02X}")),
        }
    }
    sortie
}

/// Décode une valeur reçue dans une URL (`%XX` et `+`).
fn decoder(valeur: &str) -> String {
    let octets = valeur.as_bytes();
    let mut sortie = Vec::with_capacity(octets.len());
    let mut i = 0;
    while i < octets.len() {
        match octets[i] {
            b'+' => sortie.push(b' '),
            b'%' if i + 2 < octets.len() => {
                let hex = std::str::from_utf8(&octets[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(octet) => {
                        sortie.push(octet);
                        i += 2;
                    }
                    Err(_) => sortie.push(b'%'),
                }
            }
            autre => sortie.push(autre),
        }
        i += 1;
    }
    String::from_utf8_lossy(&sortie).into_owned()
}

/// Construit un corps `application/x-www-form-urlencoded`.
fn formulaire(champs: &[(&str, &str)]) -> String {
    champs
        .iter()
        .map(|(cle, valeur)| format!("{}={}", encoder(cle), encoder(valeur)))
        .collect::<Vec<_>>()
        .join("&")
}

/// L'adresse de la page de consentement de Google.
pub fn url_autorisation(client_id: &str, redirection: &str, defi: &str, etat: &str) -> String {
    let parametres = formulaire(&[
        ("client_id", client_id),
        ("redirect_uri", redirection),
        ("response_type", "code"),
        ("scope", SCOPE),
        ("code_challenge", defi),
        ("code_challenge_method", "S256"),
        ("state", etat),
        // Sans `offline`, Google ne donne pas de jeton de rafraîchissement :
        // il faudrait se reconnecter toutes les heures.
        ("access_type", "offline"),
        // Et sans `consent`, un deuxième passage ne le redonne pas non plus —
        // Google suppose qu'on l'a déjà gardé. Après une déconnexion, ce
        // serait une connexion qui réussit et qui ne tient qu'une heure.
        ("prompt", "consent"),
    ]);
    format!("{AUTORISATION}?{parametres}")
}

/// Ce que contient la requête de retour, ligne de requête HTTP comprise.
#[derive(Debug, PartialEq, Eq)]
pub enum Retour {
    Code { code: String, etat: String },
    /// L'utilisateur a refusé, ou Google a signalé un problème.
    ///
    /// L'état y est gardé : un refus qui ne répond pas à **notre** demande
    /// vient d'ailleurs, et ne doit pas annuler la connexion en cours.
    Refus { raison: String, etat: Option<String> },
    /// Autre chose — le navigateur qui réclame son icône, par exemple.
    Autre,
}

/// Lit la première ligne d'une requête HTTP : `GET /?code=…&state=… HTTP/1.1`.
pub fn lire_retour(ligne: &str) -> Retour {
    let Some(cible) = ligne.split_whitespace().nth(1) else {
        return Retour::Autre;
    };
    let Some((_, requete)) = cible.split_once('?') else {
        return Retour::Autre;
    };

    let mut code = None;
    let mut etat = None;
    let mut erreur = None;

    for paire in requete.split('&') {
        let (cle, valeur) = paire.split_once('=').unwrap_or((paire, ""));
        match cle {
            "code" => code = Some(decoder(valeur)),
            "state" => etat = Some(decoder(valeur)),
            "error" => erreur = Some(decoder(valeur)),
            _ => {}
        }
    }

    if let Some(raison) = erreur {
        return Retour::Refus { raison, etat };
    }

    match (code, etat) {
        (Some(code), Some(etat)) => Retour::Code { code, etat },
        _ => Retour::Autre,
    }
}

/// Le déroulé complet : ouvrir la page, attendre le retour, échanger le code.
pub async fn connecter(identifiants: Identifiants) -> Result<Jetons> {
    let ecoute = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|e| OnzerError::Invalid(format!("impossible d'attendre la réponse de Google : {e}")))?;
    let port = ecoute.local_addr().map_err(OnzerError::Io)?.port();
    let redirection = format!("http://127.0.0.1:{port}");

    let pkce = Pkce::nouveau();
    // L'état protège contre une page tierce qui renverrait vers notre port un
    // code obtenu ailleurs : on n'accepte que la réponse à **notre** demande.
    let etat = uuid::Uuid::new_v4().simple().to_string();

    ouvrir_dans_le_navigateur(&url_autorisation(
        identifiants.client_id,
        &redirection,
        &pkce.defi,
        &etat,
    ))?;

    let code = tokio::time::timeout(PATIENCE, attendre_le_code(&ecoute, &etat))
        .await
        .map_err(|_| {
            OnzerError::Invalid(
                "la connexion à Google n'a pas abouti à temps. Recommence quand tu veux.".to_string(),
            )
        })??;

    echanger(identifiants, &code, &pkce.verificateur, &redirection).await
}

/// Accepte les connexions jusqu'à recevoir la bonne réponse.
async fn attendre_le_code(ecoute: &TcpListener, etat_attendu: &str) -> Result<String> {
    loop {
        let (mut flux, _) = ecoute.accept().await.map_err(OnzerError::Io)?;

        let mut tampon = vec![0u8; 8192];
        let lus = flux.read(&mut tampon).await.unwrap_or(0);
        let texte = String::from_utf8_lossy(&tampon[..lus]);
        let premiere_ligne = texte.lines().next().unwrap_or_default();

        let (page, resultat) = match lire_retour(premiere_ligne) {
            Retour::Code { code, etat } if etat == etat_attendu => {
                (PAGE_SUCCES, Some(Ok(code)))
            }
            Retour::Code { .. } => (PAGE_ECHEC, None),
            // Une page tierce peut viser notre port avec `?error=x` : sans
            // l'état attendu, ce n'est pas la réponse à notre demande.
            Retour::Refus { etat, .. } if etat.as_deref() != Some(etat_attendu) => (PAGE_VIDE, None),
            Retour::Refus { raison, .. } => (
                PAGE_ECHEC,
                Some(Err(OnzerError::Invalid(if raison == "access_denied" {
                    "connexion à Google annulée.".to_string()
                } else {
                    format!("Google a refusé la connexion : {raison}")
                }))),
            ),
            // L'icône de l'onglet, une prélecture : on répond poliment et on
            // continue d'attendre la vraie réponse.
            Retour::Autre => (PAGE_VIDE, None),
        };

        let reponse = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        let _ = flux.write_all(reponse.as_bytes()).await;
        let _ = flux.shutdown().await;

        if let Some(resultat) = resultat {
            return resultat;
        }
    }
}

const PAGE_SUCCES: &str = "<!doctype html><meta charset=utf-8><title>Onzer</title>\
<body style=\"font:16px -apple-system,sans-serif;background:#08080a;color:#eee;display:grid;place-items:center;height:100vh;margin:0\">\
<div style=\"text-align:center\"><h1 style=\"font-size:22px\">Onzer est connecté à Google Drive</h1>\
<p style=\"color:#999\">Tu peux fermer cet onglet et revenir dans Onzer.</p></div>";

const PAGE_ECHEC: &str = "<!doctype html><meta charset=utf-8><title>Onzer</title>\
<body style=\"font:16px -apple-system,sans-serif;background:#08080a;color:#eee;display:grid;place-items:center;height:100vh;margin:0\">\
<div style=\"text-align:center\"><h1 style=\"font-size:22px\">La connexion n'a pas abouti</h1>\
<p style=\"color:#999\">Reviens dans Onzer pour réessayer.</p></div>";

const PAGE_VIDE: &str = "";

/// Ouvre une adresse dans le navigateur par défaut.
fn ouvrir_dans_le_navigateur(url: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    let commande = "open";
    #[cfg(target_os = "windows")]
    let commande = "explorer";
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let commande = "xdg-open";

    std::process::Command::new(commande)
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|e| OnzerError::Invalid(format!("impossible d'ouvrir le navigateur : {e}")))
}

fn client_http() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| OnzerError::Invalid(format!("client HTTP : {e}")))
}

async fn poster_formulaire(url: &str, corps: String) -> Result<reqwest::Response> {
    client_http()?
        .post(url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(corps)
        .send()
        .await
        .map_err(|e| OnzerError::Invalid(format!("Google injoignable : {e}")))
}

async fn lire_jetons(reponse: reqwest::Response) -> Result<Jetons> {
    if !reponse.status().is_success() {
        let statut = reponse.status();
        let detail = reponse.text().await.unwrap_or_default();
        // `invalid_grant` : le jeton a été révoqué, a expiré (7 jours en mode
        // test), ou le mot de passe du compte a changé. Il faut se reconnecter,
        // et le dire en ces termes.
        if detail.contains("invalid_grant") {
            return Err(OnzerError::Invalid(EXPIREE.to_string()));
        }
        return Err(OnzerError::Invalid(format!("Google a répondu {statut} : {detail}")));
    }

    reponse
        .json::<Jetons>()
        .await
        .map_err(|e| OnzerError::Invalid(format!("réponse de Google illisible : {e}")))
}

/// Échange le code reçu contre des jetons.
async fn echanger(
    identifiants: Identifiants,
    code: &str,
    verificateur: &str,
    redirection: &str,
) -> Result<Jetons> {
    let corps = formulaire(&[
        ("client_id", identifiants.client_id),
        ("client_secret", identifiants.client_secret),
        ("code", code),
        ("code_verifier", verificateur),
        ("grant_type", "authorization_code"),
        ("redirect_uri", redirection),
    ]);
    lire_jetons(poster_formulaire(JETON, corps).await?).await
}

/// Obtient un jeton d'accès neuf à partir du jeton de rafraîchissement.
pub async fn rafraichir(identifiants: Identifiants, rafraichissement: &str) -> Result<Jetons> {
    let corps = formulaire(&[
        ("client_id", identifiants.client_id),
        ("client_secret", identifiants.client_secret),
        ("refresh_token", rafraichissement),
        ("grant_type", "refresh_token"),
    ]);
    lire_jetons(poster_formulaire(JETON, corps).await?).await
}

/// Retire à Onzer l'accès au Drive, côté Google.
///
/// Oublier le jeton sur l'appareil ne suffit pas : il resterait valide chez
/// Google, et l'application apparaîtrait toujours dans « Applications ayant
/// accès à votre compte ». Une déconnexion doit défaire ce que la connexion a
/// fait.
pub async fn revoquer(jeton: &str) -> Result<()> {
    let reponse = poster_formulaire(REVOCATION, formulaire(&[("token", jeton)])).await?;
    // Un jeton déjà invalide répond 400 : le but — qu'il ne serve plus — est
    // atteint quand même.
    if reponse.status().is_success() || reponse.status() == reqwest::StatusCode::BAD_REQUEST {
        Ok(())
    } else {
        Err(OnzerError::Invalid(format!(
            "la révocation chez Google a échoué : {}",
            reponse.status()
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// L'exemple de la RFC 7636, annexe B : si celui-là passe, le calcul est
    /// celui que Google attend.
    #[test]
    fn le_defi_suit_la_norme() {
        let pkce = Pkce::depuis("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".to_string());
        assert_eq!(pkce.defi, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn un_verificateur_neuf_respecte_les_bornes() {
        let pkce = Pkce::nouveau();
        assert!((43..=128).contains(&pkce.verificateur.len()));
        assert!(pkce
            .verificateur
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._~".contains(c)));
        assert_ne!(Pkce::nouveau().verificateur, pkce.verificateur);
    }

    #[test]
    fn l_encodage_garde_ce_qu_il_doit_et_echappe_le_reste() {
        assert_eq!(encoder("abc-_.~09"), "abc-_.~09");
        assert_eq!(
            encoder("https://www.googleapis.com/auth/drive.file"),
            "https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive.file"
        );
        assert_eq!(encoder("é"), "%C3%A9");
    }

    #[test]
    fn un_retour_valide_donne_le_code_et_l_etat() {
        let ligne = "GET /?state=abc123&code=4%2F0AbCd&scope=x HTTP/1.1";
        assert_eq!(
            lire_retour(ligne),
            Retour::Code {
                code: "4/0AbCd".to_string(),
                etat: "abc123".to_string()
            }
        );
    }

    #[test]
    fn un_refus_est_reconnu() {
        assert_eq!(
            lire_retour("GET /?error=access_denied&state=x HTTP/1.1"),
            Retour::Refus {
                raison: "access_denied".to_string(),
                etat: Some("x".to_string())
            }
        );
    }

    #[test]
    fn l_icone_de_l_onglet_n_interrompt_pas_l_attente() {
        assert_eq!(lire_retour("GET /favicon.ico HTTP/1.1"), Retour::Autre);
        assert_eq!(lire_retour(""), Retour::Autre);
    }

    #[test]
    fn l_url_de_consentement_porte_ce_qu_il_faut() {
        let url = url_autorisation("id.apps", "http://127.0.0.1:5000", "DEFI", "ETAT");
        assert!(url.starts_with(AUTORISATION));
        for attendu in [
            "client_id=id.apps",
            "redirect_uri=http%3A%2F%2F127.0.0.1%3A5000",
            "code_challenge=DEFI",
            "code_challenge_method=S256",
            "state=ETAT",
            "access_type=offline",
            "prompt=consent",
            "scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive.file",
        ] {
            assert!(url.contains(attendu), "{attendu} absent de {url}");
        }
    }
}
