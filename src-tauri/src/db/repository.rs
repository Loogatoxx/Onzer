//! Écriture et lecture de la bibliothèque en base.
//!
//! Toute insertion de morceau passe par une **transaction unique** : un import
//! interrompu ne doit jamais laisser un artiste orphelin ou une ligne de
//! recherche pointant vers un morceau inexistant.

use serde::Serialize;
use sqlx::{Sqlite, SqlitePool, Transaction};

use crate::core::{now_ms, Result};
use crate::library::naming::normalize_key;
use crate::library::TrackMetadata;

/// Tolérance de durée pour le dédoublonnage par tags.
///
/// Deux encodages du même morceau diffèrent souvent de quelques centaines de
/// millisecondes (silence de fin, gestion des trames). Deux secondes couvrent
/// ce bruit sans risquer de confondre deux titres réellement distincts.
const DURATION_TOLERANCE_MS: i64 = 2_000;

/// Tout ce qu'il faut pour faire entrer un fichier dans la bibliothèque.
pub struct NewTrack<'a> {
    pub metadata: &'a TrackMetadata,
    /// Chemin relatif à la racine, séparateur `/`.
    pub relative_path: &'a str,
    pub file_size: i64,
    pub content_hash: &'a str,
    /// Empreinte des octets audio seuls. Survit à une réécriture des tags.
    pub audio_hash: &'a str,
    pub file_modified_at: Option<i64>,
    /// Empreinte de la vignette de pochette, si une a pu être extraite.
    pub artwork_hash: Option<&'a str>,
    /// `scan`, `manual` ou `auto_import`.
    pub source: &'a str,
}

// ════════════════════════════════════════════════════════════════════════════
//  Détection de doublons
// ════════════════════════════════════════════════════════════════════════════

/// Le fichier est-il déjà connu, à l'octet près ?
pub async fn find_by_content_hash(pool: &SqlitePool, hash: &str) -> Result<Option<i64>> {
    let id = sqlx::query_scalar("SELECT id FROM tracks WHERE content_hash = ? LIMIT 1")
        .bind(hash)
        .fetch_optional(pool)
        .await?;

    Ok(id)
}

/// Le même **audio** est-il déjà connu, quels que soient ses tags ?
///
/// Premier filet du dédoublonnage, et le seul qui résiste à une réécriture des
/// tags : c'est précisément ce qui manquait quand trois exemplaires du même
/// fichier ont fini par entrer en base.
pub async fn find_by_audio_hash(pool: &SqlitePool, hash: &str) -> Result<Option<i64>> {
    let id = sqlx::query_scalar(
        "SELECT id FROM tracks WHERE audio_hash = ? AND deleted_at IS NULL LIMIT 1",
    )
    .bind(hash)
    .fetch_optional(pool)
    .await?;

    Ok(id)
}

/// Le même morceau existe-t-il sous un autre encodage ?
///
/// Seconde passe du dédoublonnage : elle rattrape le même titre ré-encodé en
/// 128 puis en 320 kbps, que l'empreinte de contenu ne peut pas rapprocher.
///
/// **L'artiste fait partie du critère.** S'en tenir au titre et à la durée
/// produirait des faux positifs sur les titres génériques : deux albums
/// différents possèdent très souvent chacun une piste « Intro » de durée
/// voisine, et elles seraient fusionnées à tort.
///
/// Quand l'artiste est inconnu (`None`), la comparaison ne porte que sur le
/// titre et la durée — c'est délibérément plus permissif, faute de mieux.
///
/// `duration_ms` vaut `None` lorsque l'appelant ignore la durée — cas d'un
/// script externe interrogeant la bibliothèque avant de télécharger. Le critère
/// de durée est alors **entièrement écarté**, et non remplacé par une valeur
/// arbitraire qui exclurait tous les morceaux d'une autre longueur.
pub async fn find_by_tags(
    pool: &SqlitePool,
    normalized_title: &str,
    normalized_artist: Option<&str>,
    duration_ms: Option<i64>,
) -> Result<Option<i64>> {
    let lower = duration_ms.map(|duration| duration - DURATION_TOLERANCE_MS);
    let upper = duration_ms.map(|duration| duration + DURATION_TOLERANCE_MS);

    let id = sqlx::query_scalar(
        // Paramètres numérotés : `?4` est réutilisé deux fois dans la clause.
        "SELECT t.id FROM tracks t
         WHERE t.normalized_title = ?1
           AND (?2 IS NULL OR t.duration_ms >= ?2)
           AND (?3 IS NULL OR t.duration_ms <= ?3)
           AND t.deleted_at IS NULL
           AND (
                ?4 IS NULL
                OR EXISTS (
                    SELECT 1 FROM track_artists ta
                      JOIN artists a ON a.id = ta.artist_id
                     WHERE ta.track_id = t.id AND a.normalized_name = ?4
                )
           )
         LIMIT 1",
    )
    .bind(normalized_title)
    .bind(lower)
    .bind(upper)
    .bind(normalized_artist)
    .fetch_optional(pool)
    .await?;

    Ok(id)
}

/// Le chemin est-il déjà occupé en base ? Utilisé au rescan pour distinguer un
/// fichier déjà indexé d'un nouveau venu.
pub async fn find_by_relative_path(pool: &SqlitePool, relative_path: &str) -> Result<Option<i64>> {
    let id = sqlx::query_scalar("SELECT id FROM tracks WHERE relative_path = ? LIMIT 1")
        .bind(relative_path)
        .fetch_optional(pool)
        .await?;

    Ok(id)
}

// ════════════════════════════════════════════════════════════════════════════
//  Insertion
// ════════════════════════════════════════════════════════════════════════════

/// Insère un morceau et tout son entourage, en une seule transaction.
pub async fn insert_track(pool: &SqlitePool, new: NewTrack<'_>) -> Result<i64> {
    let mut tx = pool.begin().await?;
    let now = now_ms();
    let metadata = new.metadata;

    // ── Artiste de rangement et album ───────────────────────────────────
    let filing_artist_id = match metadata.filing_artist() {
        Some(name) => Some(upsert_artist(&mut tx, name, now).await?),
        None => None,
    };

    let album_id = match metadata.album.as_deref() {
        Some(title) => Some(
            upsert_album(
                &mut tx,
                title,
                filing_artist_id,
                metadata.year,
                new.artwork_hash,
                now,
            )
            .await?,
        ),
        None => None,
    };

    // ── Le morceau ──────────────────────────────────────────────────────
    let normalized_title = normalize_key(&metadata.title);

    let track_id: i64 = sqlx::query_scalar(
        "INSERT INTO tracks (
            title, normalized_title, album_id, track_no, disc_no, year, duration_ms,
            relative_path, file_size, content_hash, audio_hash, file_modified_at,
            format, bitrate, sample_rate, channels,
            added_at, last_seen_at, source, lyrics,
            original_title, original_artist, original_album
         ) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
         RETURNING id",
    )
    .bind(&metadata.title)
    .bind(&normalized_title)
    .bind(album_id)
    .bind(metadata.track_no)
    .bind(metadata.disc_no)
    .bind(metadata.year)
    .bind(metadata.duration_ms)
    .bind(new.relative_path)
    .bind(new.file_size)
    .bind(new.content_hash)
    .bind(new.audio_hash)
    .bind(new.file_modified_at)
    .bind(&metadata.format)
    .bind(metadata.bitrate)
    .bind(metadata.sample_rate)
    .bind(metadata.channels.map(i64::from))
    .bind(now)
    .bind(now)
    .bind(new.source)
    .bind(metadata.lyrics.as_deref())
    // Ce que le fichier annonçait avant toute réécriture : sans cette mémoire,
    // une identification erronée serait irréversible.
    .bind(&metadata.title)
    .bind(metadata.filing_artist())
    .bind(metadata.album.as_deref())
    .fetch_one(&mut *tx)
    .await?;

    // ── Artistes, avec leur rôle ────────────────────────────────────────
    for (position, name) in metadata.artists.iter().enumerate() {
        let artist_id = upsert_artist(&mut tx, name, now).await?;
        link_artist(&mut tx, track_id, artist_id, "main", position as i64).await?;
    }

    for (position, name) in metadata.featured_artists.iter().enumerate() {
        let artist_id = upsert_artist(&mut tx, name, now).await?;
        link_artist(&mut tx, track_id, artist_id, "featuring", position as i64).await?;
    }

    // ── Genres ──────────────────────────────────────────────────────────
    for genre in &metadata.genres {
        let genre_id = upsert_genre(&mut tx, genre).await?;
        sqlx::query("INSERT OR IGNORE INTO track_genres (track_id, genre_id) VALUES (?, ?)")
            .bind(track_id)
            .bind(genre_id)
            .execute(&mut *tx)
            .await?;
    }

    // ── Index de recherche ──────────────────────────────────────────────
    let searchable_artists = metadata
        .artists
        .iter()
        .chain(metadata.featured_artists.iter())
        .chain(metadata.album_artist.iter())
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");

    sqlx::query(
        "INSERT INTO tracks_fts (track_id, title, artist_names, album_title)
         VALUES (?, ?, ?, ?)",
    )
    .bind(track_id)
    .bind(&metadata.title)
    .bind(searchable_artists)
    .bind(metadata.album.as_deref().unwrap_or(""))
    .execute(&mut *tx)
    .await?;

    // Ligne de statistiques créée d'emblée : évite un LEFT JOIN dans toutes
    // les requêtes de lecture.
    sqlx::query("INSERT INTO track_stats (track_id) VALUES (?)")
        .bind(track_id)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok(track_id)
}

async fn upsert_artist(tx: &mut Transaction<'_, Sqlite>, name: &str, now: i64) -> Result<i64> {
    let normalized = normalize_key(name);

    // `DO UPDATE SET name = name` est une mise à jour sans effet : elle sert
    // uniquement à rendre la clause RETURNING active lors d'un conflit.
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO artists (name, normalized_name, created_at) VALUES (?, ?, ?)
         ON CONFLICT(normalized_name) DO UPDATE SET name = name
         RETURNING id",
    )
    .bind(name)
    .bind(&normalized)
    .bind(now)
    .fetch_one(&mut **tx)
    .await?;

    Ok(id)
}

async fn upsert_album(
    tx: &mut Transaction<'_, Sqlite>,
    title: &str,
    album_artist_id: Option<i64>,
    year: Option<u32>,
    artwork_hash: Option<&str>,
    now: i64,
) -> Result<i64> {
    let normalized = normalize_key(title);

    // La contrainte UNIQUE porte sur un trio dont deux membres peuvent être
    // NULL, et SQLite considère deux NULL comme distincts : `ON CONFLICT` ne
    // se déclencherait donc pas. D'où la recherche explicite avec `IS`.
    let existing: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM albums
         WHERE normalized_title = ? AND album_artist_id IS ? AND year IS ?",
    )
    .bind(&normalized)
    .bind(album_artist_id)
    .bind(year)
    .fetch_optional(&mut **tx)
    .await?;

    if let Some(id) = existing {
        // La pochette n'est renseignée qu'une fois : la première piste
        // importée qui en porte une donne son visuel à tout l'album.
        if artwork_hash.is_some() {
            sqlx::query("UPDATE albums SET artwork_hash = COALESCE(artwork_hash, ?) WHERE id = ?")
                .bind(artwork_hash)
                .bind(id)
                .execute(&mut **tx)
                .await?;
        }
        return Ok(id);
    }

    let id: i64 = sqlx::query_scalar(
        "INSERT INTO albums (title, normalized_title, album_artist_id, year, artwork_hash, created_at)
         VALUES (?, ?, ?, ?, ?, ?)
         RETURNING id",
    )
    .bind(title)
    .bind(&normalized)
    .bind(album_artist_id)
    .bind(year)
    .bind(artwork_hash)
    .bind(now)
    .fetch_one(&mut **tx)
    .await?;

    Ok(id)
}

async fn upsert_genre(tx: &mut Transaction<'_, Sqlite>, name: &str) -> Result<i64> {
    let normalized = normalize_key(name);

    let id: i64 = sqlx::query_scalar(
        "INSERT INTO genres (name, normalized_name) VALUES (?, ?)
         ON CONFLICT(normalized_name) DO UPDATE SET name = name
         RETURNING id",
    )
    .bind(name)
    .bind(&normalized)
    .fetch_one(&mut **tx)
    .await?;

    Ok(id)
}

async fn link_artist(
    tx: &mut Transaction<'_, Sqlite>,
    track_id: i64,
    artist_id: i64,
    role: &str,
    position: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT OR IGNORE INTO track_artists (track_id, artist_id, role, position)
         VALUES (?, ?, ?, ?)",
    )
    .bind(track_id)
    .bind(artist_id)
    .bind(role)
    .bind(position)
    .execute(&mut **tx)
    .await?;

    Ok(())
}

/// Réécrit l'identité d'un morceau après identification.
///
/// # Pourquoi une mise à jour et non une réinsertion
///
/// Supprimer puis réinsérer serait plus simple à écrire, mais **impossible** :
/// `play_events` référence le morceau en `ON DELETE RESTRICT`, précisément pour
/// que l'historique d'écoute survive. Et c'est heureux — perdre l'historique
/// d'un morceau parce qu'on vient de corriger son titre serait absurde.
///
/// Tout se joue donc en une transaction : artistes, album, genres, index de
/// recherche et ligne du morceau, ou rien.
#[allow(clippy::too_many_arguments)]
pub async fn update_track_identity(
    pool: &SqlitePool,
    track_id: i64,
    metadata: &TrackMetadata,
    relative_path: &str,
    content_hash: &str,
    file_size: i64,
    artwork_hash: Option<&str>,
    recording_mbid: Option<&str>,
    // `score` : confiance de l'empreinte acoustique, entre 0 et 1.
    // `note`  : ce qui a emporté la décision, en clair, affiché à l'utilisateur.
    score: Option<f64>,
    note: Option<&str>,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    let now = now_ms();

    let filing_artist_id = match metadata.filing_artist() {
        Some(name) => Some(upsert_artist(&mut tx, name, now).await?),
        None => None,
    };

    let album_id = match metadata.album.as_deref() {
        Some(title) => Some(
            upsert_album(&mut tx, title, filing_artist_id, metadata.year, artwork_hash, now).await?,
        ),
        None => None,
    };

    let normalized_title = normalize_key(&metadata.title);

    sqlx::query(
        "UPDATE tracks SET
             title = ?, normalized_title = ?, album_id = ?, track_no = ?, disc_no = ?,
             year = ?, relative_path = ?, content_hash = ?, file_size = ?,
             recording_mbid = ?, identification_state = 'done', identified_at = ?,
             identification_score = ?, identification_note = ?,
             lyrics = COALESCE(?, lyrics), analysis_error = NULL
         WHERE id = ?",
    )
    .bind(&metadata.title)
    .bind(&normalized_title)
    .bind(album_id)
    .bind(metadata.track_no)
    .bind(metadata.disc_no)
    .bind(metadata.year)
    .bind(relative_path)
    .bind(content_hash)
    .bind(file_size)
    .bind(recording_mbid)
    .bind(now)
    .bind(score)
    .bind(note)
    .bind(metadata.lyrics.as_deref())
    .bind(track_id)
    .execute(&mut *tx)
    .await?;

    // Les crédits sont remplacés et non complétés : les anciens venaient de
    // tags approximatifs, les nouveaux d'une base vérifiée.
    sqlx::query("DELETE FROM track_artists WHERE track_id = ?")
        .bind(track_id)
        .execute(&mut *tx)
        .await?;

    for (position, name) in metadata.artists.iter().enumerate() {
        let artist_id = upsert_artist(&mut tx, name, now).await?;
        link_artist(&mut tx, track_id, artist_id, "main", position as i64).await?;
    }
    for (position, name) in metadata.featured_artists.iter().enumerate() {
        let artist_id = upsert_artist(&mut tx, name, now).await?;
        link_artist(&mut tx, track_id, artist_id, "featuring", position as i64).await?;
    }

    sqlx::query("DELETE FROM track_genres WHERE track_id = ?")
        .bind(track_id)
        .execute(&mut *tx)
        .await?;

    for genre in &metadata.genres {
        let genre_id = upsert_genre(&mut tx, genre).await?;
        sqlx::query("INSERT OR IGNORE INTO track_genres (track_id, genre_id) VALUES (?, ?)")
            .bind(track_id)
            .bind(genre_id)
            .execute(&mut *tx)
            .await?;
    }

    // L'index de recherche est reconstruit : il porte des noms d'artistes
    // agrégés qu'aucune mise à jour partielle ne saurait rattraper.
    sqlx::query("DELETE FROM tracks_fts WHERE track_id = ?")
        .bind(track_id)
        .execute(&mut *tx)
        .await?;

    let searchable_artists = metadata
        .artists
        .iter()
        .chain(metadata.featured_artists.iter())
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");

    sqlx::query(
        "INSERT INTO tracks_fts (track_id, title, artist_names, album_title)
         VALUES (?, ?, ?, ?)",
    )
    .bind(track_id)
    .bind(&metadata.title)
    .bind(searchable_artists)
    .bind(metadata.album.as_deref().unwrap_or(""))
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

/// Marque une identification comme infructueuse.
pub async fn mark_identification(pool: &SqlitePool, track_id: i64, state: &str) -> Result<()> {
    sqlx::query("UPDATE tracks SET identification_state = ?, identified_at = ? WHERE id = ?")
        .bind(state)
        .bind(now_ms())
        .bind(track_id)
        .execute(pool)
        .await?;

    Ok(())
}

/// Consigne le refus d'une correspondance, avec sa raison.
///
/// L'état `rejected` se distingue de `not_found` : le morceau **a** une
/// correspondance dans les bases publiques, mais elle ne résiste pas à la
/// confrontation avec les tags du fichier. Réessayer n'y changerait rien —
/// l'empreinte est déterministe. La raison est conservée pour être montrée :
/// « pourquoi ce morceau n'a-t-il pas été identifié ? » mérite une réponse.
pub async fn mark_identification_rejected(
    pool: &SqlitePool,
    track_id: i64,
    note: &str,
) -> Result<()> {
    sqlx::query(
        "UPDATE tracks SET identification_state = 'rejected', identified_at = ?,
                           identification_note = ?
          WHERE id = ?",
    )
    .bind(now_ms())
    .bind(note)
    .bind(track_id)
    .execute(pool)
    .await?;

    Ok(())
}

/// Rétablit l'identité d'origine d'un morceau.
///
/// L'état passe à `rejected` et non à `pending` : sans cela l'ouvrier
/// reprendrait le morceau au tour suivant et réappliquerait exactement la
/// correspondance que l'utilisateur vient de refuser.
pub async fn restore_identity(
    pool: &SqlitePool,
    track_id: i64,
    title: &str,
    artist: Option<&str>,
    album: Option<&str>,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    let now = now_ms();

    let artist_id = match artist.filter(|name| !name.trim().is_empty()) {
        Some(name) => Some(upsert_artist(&mut tx, name, now).await?),
        None => None,
    };

    let album_id = match album.filter(|name| !name.trim().is_empty()) {
        Some(name) => Some(upsert_album(&mut tx, name, artist_id, None, None, now).await?),
        None => None,
    };

    sqlx::query(
        "UPDATE tracks SET title = ?, normalized_title = ?, album_id = ?,
                           identification_state = 'rejected',
                           identification_note = 'tags d''origine rétablis à la main',
                           recording_mbid = NULL
          WHERE id = ?",
    )
    .bind(title)
    .bind(normalize_key(title))
    .bind(album_id)
    .bind(track_id)
    .execute(&mut *tx)
    .await?;

    sqlx::query("DELETE FROM track_artists WHERE track_id = ?")
        .bind(track_id)
        .execute(&mut *tx)
        .await?;

    if let Some(artist_id) = artist_id {
        link_artist(&mut tx, track_id, artist_id, "main", 0).await?;
    }

    // L'index de recherche doit suivre, sans quoi le morceau resterait
    // trouvable sous le nom qu'on vient d'effacer.
    //
    // Effacer puis réinsérer, comme partout ailleurs dans ce fichier : une
    // table FTS5 n'est pas une table ordinaire, et mélanger les deux façons de
    // l'écrire est le meilleur moyen de se tromper de noms de colonnes — ce
    // qui est précisément arrivé ici, avec un `UPDATE` inventant des colonnes
    // `artists` et `album` là où le schéma dit `artist_names` et
    // `album_title`.
    sqlx::query("DELETE FROM tracks_fts WHERE track_id = ?")
        .bind(track_id)
        .execute(&mut *tx)
        .await?;

    sqlx::query(
        "INSERT INTO tracks_fts (track_id, title, artist_names, album_title)
         VALUES (?, ?, ?, ?)",
    )
    .bind(track_id)
    .bind(title)
    .bind(artist.unwrap_or(""))
    .bind(album.unwrap_or(""))
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    Ok(())
}

/// Réécrit la ligne d'index d'un morceau depuis l'état courant de la base.
///
/// # Pourquoi une fonction plutôt qu'un appel à chaque endroit
///
/// L'index de recherche est une **copie** : titre, artistes et album y sont
/// dupliqués pour que FTS5 puisse les indexer. Toute copie dérive dès qu'un
/// seul chemin d'écriture l'oublie — et c'est arrivé : 113 morceaux étaient
/// trouvables sous « I migliori anni '90 », un album de compilation effacé
/// depuis, parce que rattacher une pochette changeait l'album sans toucher à
/// l'index.
///
/// Elle relit la base au lieu de recevoir les valeurs en paramètre : un
/// appelant qui se tromperait de valeurs propagerait l'erreur au lieu de la
/// corriger.
pub async fn reindex_track(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    track_id: i64,
) -> Result<()> {
    let row: Option<(String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT t.title,
                (SELECT GROUP_CONCAT(a.name, ' ') FROM track_artists ta
                   JOIN artists a ON a.id = ta.artist_id
                  WHERE ta.track_id = t.id),
                al.title
           FROM tracks t
      LEFT JOIN albums al ON al.id = t.album_id
          WHERE t.id = ?",
    )
    .bind(track_id)
    .fetch_optional(&mut **tx)
    .await?;

    let Some((title, artists, album)) = row else {
        return Ok(());
    };

    // Effacer puis réinsérer : une table FTS5 n'est pas une table ordinaire, et
    // c'est la seule façon d'écrire employée dans ce fichier.
    sqlx::query("DELETE FROM tracks_fts WHERE track_id = ?")
        .bind(track_id)
        .execute(&mut **tx)
        .await?;

    sqlx::query(
        "INSERT INTO tracks_fts (track_id, title, artist_names, album_title)
         VALUES (?, ?, ?, ?)",
    )
    .bind(track_id)
    .bind(title)
    .bind(artists.unwrap_or_default())
    .bind(album.unwrap_or_default())
    .execute(&mut **tx)
    .await?;

    Ok(())
}

/// Rattache une pochette à un morceau.
///
/// # Pourquoi cela peut créer un album
///
/// Une pochette doit se rattacher à quelque chose, et c'est l'album que
/// l'interface affiche. Un morceau rangé en single n'en a pas : sans cette
/// création, l'image serait stockée sur le disque sans que personne ne la voie.
///
/// L'album n'est créé que si l'on connaît son nom. Sinon l'image est écartée —
/// inventer un album « Sans titre » pour porter une pochette rendrait la
/// bibliothèque moins lisible qu'elle ne l'était.
pub async fn attach_artwork(
    pool: &SqlitePool,
    track_id: i64,
    artwork_hash: &str,
    album: Option<&str>,
    artist: Option<&str>,
    year: Option<u32>,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    let now = now_ms();

    let existing: Option<i64> = sqlx::query_scalar("SELECT album_id FROM tracks WHERE id = ?")
        .bind(track_id)
        .fetch_optional(&mut *tx)
        .await?
        .flatten();

    let album_id = match existing {
        // L'album existe : on ne fait que lui donner son image.
        Some(album_id) => {
            sqlx::query("UPDATE albums SET artwork_hash = ? WHERE id = ?")
                .bind(artwork_hash)
                .bind(album_id)
                .execute(&mut *tx)
                .await?;
            Some(album_id)
        }
        None => match album.map(str::trim).filter(|name| !name.is_empty()) {
            Some(title) => {
                let artist_id = match artist.map(str::trim).filter(|name| !name.is_empty()) {
                    Some(name) => Some(upsert_artist(&mut tx, name, now).await?),
                    None => None,
                };

                Some(
                    upsert_album(&mut tx, title, artist_id, year, Some(artwork_hash), now)
                        .await?,
                )
            }
            None => None,
        },
    };

    if let Some(album_id) = album_id {
        sqlx::query("UPDATE tracks SET album_id = ? WHERE id = ?")
            .bind(album_id)
            .bind(track_id)
            .execute(&mut *tx)
            .await?;
    }

    // L'album vient de changer : sans cette ligne, le morceau resterait
    // cherchable sous l'ancien et introuvable sous le nouveau.
    reindex_track(&mut tx, track_id).await?;

    tx.commit().await?;
    Ok(())
}

/// Rend son fichier à un morceau qui l'avait perdu.
///
/// # Ce qui change, et ce qui ne change pas
///
/// Seule la **localisation** est réécrite : chemin, taille, empreintes, date de
/// modification, disponibilité. Le titre, l'artiste, l'album, les paroles, les
/// favoris, l'historique d'écoute et la place dans les playlists ne bougent
/// pas — ce sont les mêmes, puisque c'est le même morceau.
///
/// C'est toute la différence avec un nouvel import, qui créerait une ligne
/// neuve et laisserait l'ancienne grisée à côté.
pub async fn reattach_file(
    pool: &SqlitePool,
    track_id: i64,
    relative_path: &str,
    file_size: i64,
    content_hash: &str,
    audio_hash: &str,
    file_modified_at: Option<i64>,
) -> Result<()> {
    sqlx::query(
        "UPDATE tracks
            SET relative_path    = ?,
                file_size        = ?,
                content_hash     = ?,
                audio_hash       = ?,
                file_modified_at = ?,
                is_available     = 1,
                last_seen_at     = ?
          WHERE id = ?",
    )
    .bind(relative_path)
    .bind(file_size)
    .bind(content_hash)
    .bind(audio_hash)
    .bind(file_modified_at)
    .bind(now_ms())
    .bind(track_id)
    .execute(pool)
    .await?;

    Ok(())
}

/// Rattache un album à un morceau qui n'en avait pas, sans pochette.
///
/// # Pourquoi ce jumeau de [`attach_artwork`]
///
/// Un catalogue peut connaître l'album sans en servir l'image, ou l'image peut
/// échouer à se télécharger. Refuser d'écrire l'album dans ces cas-là
/// laisserait un **tiret** dans l'interface alors que l'information est là :
/// un nom d'album sans pochette reste très supérieur à rien du tout.
///
/// Un morceau qui a déjà un album n'est pas touché : cette fonction ne sert
/// qu'à combler un vide, jamais à corriger un choix antérieur.
pub async fn attach_album_only(
    pool: &SqlitePool,
    track_id: i64,
    album: &str,
    artist: Option<&str>,
    year: Option<u32>,
) -> Result<()> {
    let title = album.trim();
    if title.is_empty() {
        return Ok(());
    }

    let mut tx = pool.begin().await?;
    let now = now_ms();

    let existing: Option<i64> = sqlx::query_scalar("SELECT album_id FROM tracks WHERE id = ?")
        .bind(track_id)
        .fetch_optional(&mut *tx)
        .await?
        .flatten();

    if existing.is_some() {
        return Ok(());
    }

    let artist_id = match artist.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => Some(upsert_artist(&mut tx, name, now).await?),
        None => None,
    };

    let album_id = upsert_album(&mut tx, title, artist_id, year, None, now).await?;

    sqlx::query("UPDATE tracks SET album_id = ? WHERE id = ?")
        .bind(album_id)
        .bind(track_id)
        .execute(&mut *tx)
        .await?;

    reindex_track(&mut tx, track_id).await?;

    tx.commit().await?;
    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════
//  Lecture
// ════════════════════════════════════════════════════════════════════════════

/// Projection commune à toutes les vues de morceaux.
///
/// # Pourquoi une constante et non six copies
///
/// Cette liste de colonnes était recopiée dans six requêtes — bibliothèque,
/// playlists, artistes, catégories, accueil, recherche. Ajouter un champ à
/// `TrackSummary` obligeait à les retrouver toutes ; en oublier une ne casse
/// pas la compilation, mais fait **échouer la requête à l'exécution**, et la
/// page concernée reste vide sans rien dire.
///
/// C'est exactement ce qui s'est produit en ajoutant `has_synced` : l'accueil,
/// les playlists, les artistes et les catégories se sont tus d'un coup. Une
/// seule source pour cette liste supprime la classe entière de défaut.
///
/// L'alias `t` désigne `tracks`, `al` désigne `albums` : toute requête qui
/// utilise cette projection doit les fournir.
pub const TRACK_COLUMNS: &str = "t.id, t.title,
                (SELECT a.name FROM track_artists ta
                   JOIN artists a ON a.id = ta.artist_id
                  WHERE ta.track_id = t.id AND ta.role = 'main'
                  ORDER BY ta.position LIMIT 1) AS artist,
                al.title AS album, t.album_id, t.year, t.track_no, t.duration_ms, t.format,
                t.relative_path, t.is_available, al.artwork_hash, t.is_loved, t.added_at,
                (t.lyrics IS NOT NULL AND t.lyrics <> '') AS has_lyrics,
                (t.lyrics LIKE '%[__:__%')               AS has_synced,
                COALESCE((SELECT ts.play_count FROM track_stats ts
                           WHERE ts.track_id = t.id), 0)  AS play_count";

/// Vue d'un morceau destinée à l'interface.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct TrackSummary {
    pub id: i64,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// Pour ouvrir la page de l'album : son nom ne suffit pas à le désigner,
    /// deux albums homonymes existent.
    pub album_id: Option<i64>,
    pub year: Option<i64>,
    pub track_no: Option<i64>,
    pub duration_ms: i64,
    pub format: String,
    pub relative_path: String,
    pub is_available: bool,
    pub artwork_hash: Option<String>,
    pub is_loved: bool,
    /// Date d'ajout à la bibliothèque, en secondes Unix. Affichée en colonne.
    pub added_at: i64,
    /// Le morceau porte-t-il des paroles ?
    ///
    /// Le contenu n'est pas renvoyé — sur une liste de trois cents lignes, cela
    /// représenterait des centaines de kilo-octets pour afficher une pastille.
    pub has_lyrics: bool,
    /// Les paroles défilent-elles avec la musique ?
    ///
    /// Distinct de `has_lyrics` : un morceau peut porter son texte sans aucun
    /// horodatage, et c'est là qu'on peut lui proposer de le caler.
    pub has_synced: bool,
    /// Combien de fois **on** l'a écouté.
    ///
    /// Compté depuis le premier jour dans `track_stats`, et affiché nulle
    /// part jusqu'ici. C'est le seul chiffre qu'un lecteur local puisse donner
    /// et qu'un service en ligne ne donne pas : le sien est mondial, celui-ci
    /// est le tien.
    ///
    /// Sous-requête corrélée plutôt que jointure : `track_stats` n'a de ligne
    /// que pour ce qu'on a écouté, et une jointure gauche de plus sur six
    /// requêtes se paie plus cher qu'une lecture par clé primaire.
    pub play_count: i64,
}

/// Liste les morceaux, du plus récemment ajouté au plus ancien.
pub async fn list_tracks(
    pool: &SqlitePool,
    limit: i64,
    offset: i64,
    sort: Sort,
) -> Result<Vec<TrackSummary>> {
    let sql = format!(
        "SELECT {TRACK_COLUMNS}
           FROM tracks t
      LEFT JOIN albums al ON al.id = t.album_id
          WHERE t.deleted_at IS NULL
       ORDER BY {}
          LIMIT ? OFFSET ?",
        sort.clause()
    );

    let tracks = sqlx::query_as::<_, TrackSummary>(&sql)
        .bind(limit)
        .bind(offset)
        .fetch_all(pool)
        .await?;

    Ok(tracks)
}

/// Comment ordonner une liste de morceaux.
///
/// # Pourquoi le tri se fait en base et non à l'écran
///
/// La bibliothèque s'affiche par pages de cent (ADR-064). Trier ce qui est
/// affiché ne trierait que ces cent-là : « ordre alphabétique » rendrait une
/// page rangée au milieu d'un tout qui ne l'est pas — plus déroutant que pas
/// de tri du tout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sort {
    pub column: SortColumn,
    /// Ordre décroissant : Z→A, du plus long au plus court, du plus récent.
    pub descending: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortColumn {
    /// Ordre d'entrée dans la bibliothèque : le défaut, et le seul qui ne
    /// prétende rien.
    Added,
    Title,
    Artist,
    Album,
    Duration,
    /// Le nombre d'écoutes, du plus joué au moins joué.
    Plays,
}

impl Default for Sort {
    fn default() -> Self {
        Self {
            column: SortColumn::Added,
            descending: true,
        }
    }
}

impl Sort {
    /// La clause `ORDER BY` correspondante.
    ///
    /// Aucune donnée de l'utilisateur n'entre ici : les colonnes sont un jeu
    /// fermé, et le sens de tri un booléen. C'est ce qui rend l'interpolation
    /// dans la requête sans danger.
    fn clause(self) -> String {
        let sens = if self.descending { "DESC" } else { "ASC" };

        let critere = match self.column {
            SortColumn::Added => "t.added_at",
            // `COLLATE NOCASE` : sans lui, « Zaho » précède « adele », l'ordre
            // ASCII plaçant toutes les majuscules avant les minuscules.
            SortColumn::Title => "t.title COLLATE NOCASE",
            SortColumn::Artist => "artist COLLATE NOCASE",
            SortColumn::Album => "album COLLATE NOCASE",
            SortColumn::Duration => "t.duration_ms",
            // L'alias de la projection : SQLite accepte qu'un ORDER BY s'y
            // réfère, et cela évite d'écrire la sous-requête deux fois.
            SortColumn::Plays => "play_count",
        };

        // # Les inconnus à la fin, dans les deux sens
        //
        // SQLite range NULL avant tout en ordre croissant : trier par artiste
        // ouvrait la bibliothèque sur une page entière d'« Artiste inconnu ».
        // Comme Spotify, ce qui n'a pas de nom passe après ce qui en a un,
        // quel que soit le sens.
        let vides = match self.column {
            SortColumn::Artist | SortColumn::Album => " NULLS LAST",
            _ => "",
        };

        // Départage stable : deux morceaux de même durée doivent toujours
        // sortir dans le même ordre, sans quoi la page change à chaque appel.
        format!("{critere} {sens}{vides}, t.id DESC")
    }
}

#[cfg(test)]
mod tests_tri {
    use super::*;

    #[test]
    fn les_artistes_inconnus_passent_apres_les_autres_dans_les_deux_sens() {
        for descending in [false, true] {
            let clause = Sort { column: SortColumn::Artist, descending }.clause();
            assert!(clause.contains("NULLS LAST"), "{clause}");
        }
        let titre = Sort { column: SortColumn::Title, descending: false }.clause();
        assert!(!titre.contains("NULLS"), "{titre}");
    }
}

/// Charge des morceaux par identifiant, **en préservant l'ordre demandé**.
///
/// L'ordre compte : c'est celui de la file de lecture. `IN (…)` ne le garantit
/// pas, le tri est donc refait côté Rust.
pub async fn tracks_by_ids(pool: &SqlitePool, ids: &[i64]) -> Result<Vec<TrackSummary>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }

    let placeholders = std::iter::repeat_n("?", ids.len()).collect::<Vec<_>>().join(",");
    let sql = format!(
        "SELECT {TRACK_COLUMNS}
           FROM tracks t
      LEFT JOIN albums al ON al.id = t.album_id
          WHERE t.id IN ({placeholders}) AND t.deleted_at IS NULL"
    );

    let mut query = sqlx::query_as::<_, TrackSummary>(&sql);
    for id in ids {
        query = query.bind(id);
    }

    let found = query.fetch_all(pool).await?;

    let mut by_id: std::collections::HashMap<i64, TrackSummary> =
        found.into_iter().map(|track| (track.id, track)).collect();

    Ok(ids.iter().filter_map(|id| by_id.remove(id)).collect())
}

/// Recherche plein texte. Le terme est protégé pour que la ponctuation saisie
/// par l'utilisateur ne soit pas interprétée comme de la syntaxe FTS5.
pub async fn search_tracks(pool: &SqlitePool, query: &str, limit: i64) -> Result<Vec<TrackSummary>> {
    let sanitized = query.replace('"', " ");
    let terms = sanitized
        .split_whitespace()
        .map(|term| format!("\"{term}\"*"))
        .collect::<Vec<_>>()
        .join(" ");

    if terms.is_empty() {
        return Ok(Vec::new());
    }

    let sql = format!(
        "SELECT {TRACK_COLUMNS}
           FROM tracks_fts f
           JOIN tracks t ON t.id = f.track_id
      LEFT JOIN albums al ON al.id = t.album_id
          WHERE tracks_fts MATCH ? AND t.deleted_at IS NULL
       ORDER BY rank
          LIMIT ?"
    );

    let tracks = sqlx::query_as::<_, TrackSummary>(&sql)
    .bind(terms)
    .bind(limit)
    .fetch_all(pool)
    .await?;

    Ok(tracks)
}

/// Compteurs affichés dans l'interface.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryCounts {
    pub tracks: i64,
    pub artists: i64,
    pub albums: i64,
    pub unavailable: i64,
}

pub async fn counts(pool: &SqlitePool) -> Result<LibraryCounts> {
    Ok(LibraryCounts {
        tracks: scalar(pool, "SELECT COUNT(*) FROM tracks WHERE deleted_at IS NULL").await?,
        artists: scalar(pool, "SELECT COUNT(*) FROM artists").await?,
        albums: scalar(pool, "SELECT COUNT(*) FROM albums").await?,
        unavailable: scalar(
            pool,
            "SELECT COUNT(*) FROM tracks WHERE is_available = 0 AND deleted_at IS NULL",
        )
        .await?,
    })
}

async fn scalar(pool: &SqlitePool, query: &str) -> Result<i64> {
    Ok(sqlx::query_scalar(query).fetch_one(pool).await?)
}

/// Journalise un import, en conservant le chemin d'origine.
///
/// L'import déplaçant les fichiers (ADR-007), c'est cette trace qui rend
/// l'opération annulable.
pub async fn record_import(
    pool: &SqlitePool,
    source_path: &str,
    destination_path: Option<&str>,
    origin: &str,
    state: &str,
    track_id: Option<i64>,
    error: Option<&str>,
) -> Result<()> {
    let now = now_ms();

    sqlx::query(
        "INSERT INTO import_jobs
             (source_path, destination_path, origin, state, track_id, error, created_at, completed_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(source_path)
    .bind(destination_path)
    .bind(origin)
    .bind(state)
    .bind(track_id)
    .bind(error)
    .bind(now)
    .bind(now)
    .execute(pool)
    .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La projection commune doit correspondre au type qu'elle remplit.
    ///
    /// Ce test attrape ce que le compilateur ne voit pas : une colonne
    /// ajoutée à `TrackSummary` sans l'être à la requête ne casse rien à la
    /// compilation, mais fait échouer la lecture **à l'exécution** — et la
    /// page concernée reste vide sans rien dire.
    #[tokio::test]
    async fn la_projection_commune_remplit_le_resume() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::db::connect(&dir.path().join("onzer.db")).await.unwrap();
        crate::db::migrate(&pool).await.unwrap();

        sqlx::query(
            "INSERT INTO tracks (title, normalized_title, duration_ms, relative_path,
                                 file_size, content_hash, format, added_at, source, lyrics)
             VALUES ('Macarena','macarena',200000,'a.mp3',1,'h','mp3',0,'scan','[00:01.00]x')",
        )
        .execute(&pool)
        .await
        .unwrap();

        let sql = format!(
            "SELECT {TRACK_COLUMNS} FROM tracks t
          LEFT JOIN albums al ON al.id = t.album_id
              WHERE t.deleted_at IS NULL"
        );

        let rows = sqlx::query_as::<_, TrackSummary>(&sql)
            .fetch_all(&pool)
            .await
            .expect("la projection doit correspondre à TrackSummary");

        assert_eq!(rows.len(), 1);
        assert!(rows[0].has_lyrics && rows[0].has_synced);
    }

    /// Personne ne redéclare la projection dans son coin.
    ///
    /// Six copies de cette liste de colonnes vivaient dans le code ; en
    /// oublier une lors d'un ajout a rendu muets l'accueil, les playlists, les
    /// artistes et les catégories d'un seul coup. Une constante ne protège que
    /// si tout le monde s'en sert.
    #[test]
    fn aucune_requete_ne_recopie_la_projection() {
        let racine = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut fautives = Vec::new();

        // Le motif est assemblé à l'exécution : écrit d'un seul tenant, il
        // apparaîtrait dans ce fichier de test et s'y dénoncerait lui-même.
        let marqueur = format!("AS has_{}", "lyrics");

        parcourir(&racine, &mut |chemin, contenu| {
            // Une seule occurrence est permise dans ce fichier : la constante
            // elle-même. L'exempter entièrement avait laissé passer deux
            // requêtes écrites à la main juste en dessous — et c'est
            // exactement ce que ce test devait attraper.
            let permises = usize::from(chemin.ends_with("db/repository.rs"));

            if contenu.matches(marqueur.as_str()).count() > permises {
                fautives.push(chemin.display().to_string());
            }
        });

        assert!(
            fautives.is_empty(),
            "ces fichiers recopient la projection au lieu d'utiliser TRACK_COLUMNS : {fautives:?}"
        );
    }

    fn parcourir(dir: &std::path::Path, action: &mut impl FnMut(&std::path::Path, &str)) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };

        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                parcourir(&path, action);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                if let Ok(contenu) = std::fs::read_to_string(&path) {
                    action(&path, &contenu);
                }
            }
        }
    }

    async fn base() -> (tempfile::TempDir, SqlitePool) {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::db::connect(&dir.path().join("test.db")).await.unwrap();
        crate::db::migrate(&pool).await.unwrap();
        (dir, pool)
    }

    fn metadata(title: &str, artist: &str, album: &str) -> TrackMetadata {
        TrackMetadata {
            title: title.to_string(),
            artists: vec![artist.to_string()],
            featured_artists: Vec::new(),
            album_artist: None,
            album: Some(album.to_string()),
            track_no: None,
            disc_no: None,
            year: None,
            genres: Vec::new(),
            duration_ms: 200_000,
            bitrate: None,
            sample_rate: None,
            channels: None,
            format: "mp3".to_string(),
            artwork: None,
            lyrics: None,
            from_filename: false,
        }
    }

    async fn inserer(pool: &SqlitePool, meta: &TrackMetadata, path: &str) -> i64 {
        insert_track(
            pool,
            NewTrack {
                metadata: meta,
                relative_path: path,
                file_size: 1,
                content_hash: path,
                audio_hash: path,
                file_modified_at: None,
                artwork_hash: None,
                source: "scan",
            },
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn retablir_lidentite_met_a_jour_lindex_de_recherche() {
        // # Le défaut que ce test verrouille
        //
        // `restore_identity` écrivait dans `tracks_fts` avec des noms de
        // colonnes inventés — `artists` et `album` là où le schéma dit
        // `artist_names` et `album_title`. La transaction échouait, et
        // l'utilisateur voyait « no such column: artists » en cliquant sur
        // « Rétablir ».
        //
        // Rien ne l'avait attrapé parce que rien ne testait cette fonction.
        // Chercher le morceau après coup est le seul assert qui touche
        // réellement l'index.
        let (_dir, pool) = base().await;
        let meta = metadata("carmen", "Stromae", "Ipséité");
        let track_id = inserer(&pool, &meta, "Stromae/Ipseite/carmen.mp3").await;

        restore_identity(&pool, track_id, "Θ. Macarena", Some("Damso"), None)
            .await
            .unwrap();

        let sous_le_bon_nom = search_tracks(&pool, "Macarena", 10).await.unwrap();
        assert_eq!(sous_le_bon_nom.len(), 1, "le morceau doit être retrouvé sous son vrai titre");
        assert_eq!(sous_le_bon_nom[0].title, "Θ. Macarena");
        assert_eq!(sous_le_bon_nom[0].artist.as_deref(), Some("Damso"));

        let sous_lancien_nom = search_tracks(&pool, "carmen", 10).await.unwrap();
        assert!(
            sous_lancien_nom.is_empty(),
            "le morceau ne doit plus répondre au nom qu'on vient d'effacer"
        );
    }

    #[tokio::test]
    async fn retablir_lidentite_empeche_de_reproposer_la_correspondance() {
        // L'état `rejected`, et non `pending` : sans lui l'ouvrier reprendrait
        // le morceau au tour suivant et réappliquerait ce que l'utilisateur
        // vient de refuser.
        let (_dir, pool) = base().await;
        let meta = metadata("carmen", "Stromae", "Ipséité");
        let track_id = inserer(&pool, &meta, "Stromae/Ipseite/carmen.mp3").await;

        mark_identification(&pool, track_id, "done").await.unwrap();
        restore_identity(&pool, track_id, "Θ. Macarena", Some("Damso"), None)
            .await
            .unwrap();

        let (etat, mbid): (String, Option<String>) = sqlx::query_as(
            "SELECT identification_state, recording_mbid FROM tracks WHERE id = ?",
        )
        .bind(track_id)
        .fetch_one(&pool)
        .await
        .unwrap();

        assert_eq!(etat, "rejected");
        assert!(mbid.is_none(), "la correspondance refusée ne doit plus être référencée");
    }

    #[tokio::test]
    async fn retablir_sans_artiste_ne_laisse_pas_de_credit_fantome() {
        let (_dir, pool) = base().await;
        let meta = metadata("Titre", "Ancien artiste", "Album");
        let track_id = inserer(&pool, &meta, "Ancien/Album/Titre.mp3").await;

        restore_identity(&pool, track_id, "Titre", None, None).await.unwrap();

        let credits: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM track_artists WHERE track_id = ?")
                .bind(track_id)
                .fetch_one(&pool)
                .await
                .unwrap();

        assert_eq!(credits, 0);
    }
}
