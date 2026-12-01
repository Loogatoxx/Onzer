//! Commandes de la synchronisation par Google Drive.
//!
//! Aucune logique ici : tout est dans `crate::drive`.

use tauri::{AppHandle, State};

use crate::core::Result;
use crate::drive::{self, RapportDrive, RapportFichiers, Statut};
use crate::sync::fusion::Portee;
use crate::AppState;

/// L'état de la connexion, sans toucher au réseau.
#[tauri::command]
pub async fn drive_status(state: State<'_, AppState>) -> Result<Statut> {
    drive::statut(&state.pool).await
}

/// Ouvre la page de Google dans le navigateur, et attend que l'utilisateur
/// accepte.
#[tauri::command]
pub async fn drive_connect(state: State<'_, AppState>) -> Result<Statut> {
    drive::connecter(&state.pool).await
}

/// Retire l'accès chez Google, puis l'oublie ici.
#[tauri::command]
pub async fn drive_disconnect(state: State<'_, AppState>) -> Result<Statut> {
    drive::deconnecter(&state.pool).await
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
    let paths = state.paths.read().await.clone();
    let rapport =
        drive::synchroniser_tout(&state.pool, &paths, lecture, &portee, annoncer(&app)).await?;

    // L'écran de la bibliothèque doit voir les favoris, playlists et morceaux
    // reçus, exactement comme après une synchronisation par Wi-Fi.
    for appareil in &rapport.appareils {
        crate::sync::prevenir_compte(&app, &appareil.appareil, appareil.favoris + appareil.paroles + appareil.playlists);
    }
    if rapport.recus > 0 {
        crate::sync::prevenir_compte(&app, "Google Drive", rapport.recus);
        crate::library::doublons::trier_en_arriere_plan(state.pool.clone(), paths.clone());
    }

    Ok(rapport)
}

/// L'avancement d'un transfert, vers l'interface.
///
/// Le même événement que le transfert par Wi-Fi : la barre de progression
/// n'a pas à savoir par où passent les fichiers.
fn annoncer(app: &AppHandle) -> impl Fn(usize, usize, &str) + '_ {
    move |fait, total, titre| {
        use tauri::Emitter;
        let _ = app.emit(
            crate::sync::EVENEMENT_TRANSFERT,
            crate::sync::client::Avancement {
                fait,
                total,
                titre: titre.to_string(),
            },
        );
    }
}

/// Dépose sur Drive **toute** la bibliothèque — le miroir complet.
#[tauri::command]
pub async fn drive_send_files(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<RapportFichiers> {
    let paths = state.paths.read().await.clone();
    drive::envoyer_les_morceaux(&state.pool, &paths, drive::Etendue::Tout, annoncer(&app)).await
}

/// Récupère depuis Drive les morceaux des autres appareils qui manquent ici.
#[tauri::command]
pub async fn drive_fetch_files(
    app: AppHandle,
    state: State<'_, AppState>,
    scope: Option<Portee>,
) -> Result<RapportFichiers> {
    let paths = state.paths.read().await.clone();
    let lecture = super::appairage::lecture_courante(&app).await;
    let portee = scope.unwrap_or_default();
    let rapport =
        drive::recuperer_les_manquants(&state.pool, &paths, lecture, &portee, annoncer(&app)).await?;

    // La bibliothèque a changé sous les pieds de l'écran : il doit le savoir.
    if rapport.recus > 0 {
        crate::sync::prevenir_compte(&app, "Google Drive", rapport.recus);
        crate::library::doublons::trier_en_arriere_plan(state.pool.clone(), paths.clone());
    }
    Ok(rapport)
}

/// Arrête le transfert en cours, après le morceau en train de passer.
#[tauri::command]
pub async fn drive_stop_transfer() -> Result<()> {
    drive::arreter_le_transfert();
    Ok(())
}
