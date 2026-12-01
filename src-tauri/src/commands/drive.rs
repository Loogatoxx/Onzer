//! Commandes de la synchronisation par Google Drive.
//!
//! Aucune logique ici : tout est dans `crate::drive`.

use tauri::{AppHandle, State};

use crate::core::Result;
use crate::drive::{self, RapportDrive, Statut};
use crate::sync::fusion::Portee;
use crate::AppState;

/// L'état de la connexion, sans toucher au réseau.
#[tauri::command]
pub async fn drive_status() -> Result<Statut> {
    drive::statut().await
}

/// Ouvre la page de Google dans le navigateur, et attend que l'utilisateur
/// accepte.
#[tauri::command]
pub async fn drive_connect() -> Result<Statut> {
    drive::connecter().await
}

/// Retire l'accès chez Google, puis l'oublie ici.
#[tauri::command]
pub async fn drive_disconnect() -> Result<Statut> {
    drive::deconnecter().await
}

/// Relève les états des autres appareils sur Drive, fusionne, dépose le nôtre.
#[tauri::command]
pub async fn drive_sync(
    app: AppHandle,
    state: State<'_, AppState>,
    // `scope` absent veut dire tout, comme pour la synchronisation par Wi-Fi.
    scope: Option<Portee>,
) -> Result<RapportDrive> {
    let lecture = super::appairage::lecture_courante(&app).await;
    let portee = scope.unwrap_or_default();
    let rapport = drive::synchroniser(&state.pool, lecture, &portee).await?;

    // L'écran de la bibliothèque doit voir les favoris et playlists reçus,
    // exactement comme après une synchronisation par Wi-Fi.
    for appareil in &rapport.appareils {
        crate::sync::prevenir_compte(&app, &appareil.appareil, appareil.favoris + appareil.paroles + appareil.playlists);
    }

    Ok(rapport)
}
