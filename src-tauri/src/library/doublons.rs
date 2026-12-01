//! Le tri automatique des doublons.
//!
//! # Le principe
//!
//! Deux morceaux sont **candidats** s'ils partagent un artiste et, une fois le
//! bruit retiré, le même titre. Un candidat n'est un doublon que si **le son**
//! le confirme : leurs empreintes acoustiques sont comparées, et seules celles
//! qui se recouvrent presque entièrement désignent le même enregistrement.
//!
//! # Souple sur les noms, strict sur les versions
//!
//! Souple : « Titre (feat. X) », « TITRE », « Titre - Remastered 2011 » sont
//! le même titre. Les tags varient d'une source à l'autre pour un même
//! enregistrement, et s'y arrêter laisserait passer la plupart des doublons.
//!
//! Strict : une version **live**, un **remix**, une version **acoustique** ou
//! **slowed** ne sont jamais le doublon de l'original, même au même titre et à
//! la même durée. Ce sont des morceaux que l'on garde exprès.
//!
//! # Pourquoi le son a le dernier mot
//!
//! Deux morceaux au même titre, du même artiste, de durées voisines peuvent
//! être deux enregistrements différents — une piste bonus réenregistrée, un
//! interlude homonyme. Les noms ne le disent pas ; l'empreinte, si.

use std::collections::BTreeSet;

use unicode_normalization::UnicodeNormalization;

/// Les mots qui signalent une **version** — et donc un autre morceau.
///
/// Chaque entrée associe les formes rencontrées à un nom canonique : « rmx » et
/// « remix » sont la même indication, et deux copies qui la portent l'une et
/// l'autre restent comparables.
const MARQUEURS: &[(&str, &[&str])] = &[
    ("live", &["live", "concert", "unplugged", "session", "sessions"]),
    ("remix", &["remix", "rmx", "rework", "bootleg", "flip", "vip"]),
    ("acoustique", &["acoustic", "acoustique", "unplugged"]),
    ("instrumental", &["instrumental", "instru", "instrumentale", "beat"]),
    ("a cappella", &["acapella", "acappella", "cappella"]),
    ("edit", &["edit", "radio"]),
    ("longue", &["extended", "long"]),
    ("slowed", &["slowed", "slow", "reverb"]),
    ("accelere", &["sped", "speed", "spedup", "nightcore"]),
    ("8d", &["8d"]),
    ("karaoke", &["karaoke"]),
    ("demo", &["demo", "maquette"]),
    ("reprise", &["cover", "reprise"]),
    ("clean", &["clean", "censored", "radio-edit"]),
    ("piano", &["piano", "orchestral", "symphonic", "orchestra"]),
    ("mix", &["mix", "megamix", "mashup"]),
];

/// Le bruit qui ne change pas le morceau : retiré avant de comparer les titres.
///
/// Un segment entre parenthèses ou crochets qui commence par l'un de ces mots
/// disparaît en entier : « (feat. Damso) », « [Remastered 2011] ».
const BRUIT: &[&str] = &[
    "feat", "ft", "featuring", "with", "avec", "prod", "remaster", "remastered", "explicit",
    "official", "audio", "lyrics", "paroles", "bonus", "deluxe", "album version", "original",
    "single", "hq", "hd",
];

/// Minuscule, sans accents.
fn aplatir(texte: &str) -> String {
    texte
        .nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .collect::<String>()
        .to_lowercase()
}

/// Les mots d'un texte déjà aplati.
fn mots(texte: &str) -> impl Iterator<Item = &str> {
    texte
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .map(|m| m.trim_matches('-'))
        .filter(|m| !m.is_empty())
}

fn est_bruit(segment: &str) -> bool {
    let segment = segment.trim().trim_start_matches(['(', '[', '-', ' ']);
    BRUIT.iter().any(|b| {
        segment.starts_with(b)
            && segment[b.len()..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric())
    })
}

/// Le titre débarrassé de ce qui ne change pas le morceau.
///
/// « Albiceleste (feat. Josman) » et « ALBICELESTE » donnent la même clé ;
/// « Albiceleste (Live) » en garde la trace — mais c'est `marqueurs` qui
/// décide qu'il s'agit d'une autre version.
pub fn cle_titre(titre: &str) -> String {
    let plat = aplatir(titre);
    let mut garde = String::with_capacity(plat.len());

    // Les segments entre parenthèses ou crochets.
    let mut reste = plat.as_str();
    while let Some(debut) = reste.find(['(', '[']) {
        let fermant = if reste.as_bytes()[debut] == b'(' { ')' } else { ']' };
        garde.push_str(&reste[..debut]);
        match reste[debut..].find(fermant) {
            Some(longueur) => {
                let segment = &reste[debut + 1..debut + longueur];
                if !est_bruit(segment) {
                    garde.push(' ');
                    garde.push_str(segment);
                }
                reste = &reste[debut + longueur + 1..];
            }
            None => {
                reste = &reste[debut..];
                break;
            }
        }
    }
    garde.push_str(reste);

    // « Titre - Remastered 2011 », « Titre feat. X » : la suite après un tiret
    // ou un « feat » hors parenthèses.
    let mut cle = garde;
    for separateur in [" - ", " – ", " — "] {
        if let Some(position) = cle.find(separateur) {
            if est_bruit(&cle[position + separateur.len()..]) {
                cle.truncate(position);
            }
        }
    }
    for amorce in [" feat ", " feat. ", " ft ", " ft. ", " featuring "] {
        if let Some(position) = cle.find(amorce) {
            cle.truncate(position);
        }
    }

    crate::library::naming::normalize_key(&cle)
}

/// Les indications de version présentes dans un titre.
pub fn marqueurs(titre: &str) -> BTreeSet<&'static str> {
    let plat = aplatir(titre);
    let mut trouves = BTreeSet::new();
    for mot in mots(&plat) {
        for (canonique, formes) in MARQUEURS {
            if formes.contains(&mot) {
                trouves.insert(*canonique);
            }
        }
    }
    trouves
}

/// La part des deux empreintes qui se correspondent, de 0 à 1.
///
/// Chromaprint aligne les deux empreintes et rend les segments communs, avec
/// pour chacun un score de 0 (identiques) à 32 (sans rapport). On ne compte
/// que les segments assez proches, rapportés à l'empreinte la plus courte : un
/// fichier qui commence par deux secondes de silence de plus reste le même
/// enregistrement.
pub fn similarite(a: &[u32], b: &[u32]) -> f64 {
    let config = rusty_chromaprint::Configuration::preset_test2();
    let Ok(segments) = rusty_chromaprint::match_fingerprints(a, b, &config) else {
        return 0.0;
    };
    let plus_courte = a.len().min(b.len());
    if plus_courte == 0 {
        return 0.0;
    }
    let couverts: usize = segments
        .iter()
        .filter(|s| s.score < SEUIL_SEGMENT)
        .map(|s| s.items_count)
        .sum();
    (couverts as f64 / plus_courte as f64).min(1.0)
}

/// Le score au-delà duquel un segment ne compte pas comme semblable.
///
/// Sur 32 bits, un écart moyen de dix bits reste le même son réencodé ;
/// au-delà, ce sont des sons différents qui partagent une rythmique.
pub const SEUIL_SEGMENT: f64 = 10.0;

// ════════════════════════════════════════════════════════════════════════════
//  Le tri
// ════════════════════════════════════════════════════════════════════════════

/// Au-dessus, deux morceaux sont le même enregistrement.
///
/// Fixé sur la bibliothèque réelle : les vrais doublons y sortaient à 0,96 et
/// au-delà — la plupart à 1,00 —, et les versions voisines qu'on garde exprès
/// à 0,83 (une version avec une autre voix) et 0,71 (un autre mixage). Le
/// seuil passe entre les deux, du côté prudent : dans le doute, on garde tout.
pub const SEUIL_DOUBLON: f64 = 0.90;

/// Au-delà de cet écart de durée, ce n'est plus la même coupe du morceau.
///
/// Les vrais doublons mesurés différaient de 0 à 7 secondes — silence en tête
/// ou en fin, autre édition du même enregistrement. Une version radio qui en
/// perd trente n'est pas un doublon de la version album.
pub const ECART_MAX_MS: i64 = 15_000;

/// Les paires déjà jugées différentes, gardées pour ne pas recalculer leurs
/// empreintes à chaque démarrage.
const JUGEES: &str = "doublons_juges_differents";

/// Ce qu'un tri a fait.
#[derive(Debug, Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RapportTri {
    /// Morceaux fusionnés dans un meilleur exemplaire.
    pub fusionnes: u64,
    /// Fichiers rangés dans `_Doublons`.
    pub fichiers_ecartes: u64,
    /// Paires examinées et reconnues comme des morceaux différents.
    pub differents: u64,
    /// Paires dont un fichier n'a pas pu être écouté : réessayées plus tard.
    pub illisibles: u64,
}

impl RapportTri {
    pub fn est_vide(&self) -> bool {
        self.fusionnes == 0 && self.differents == 0 && self.illisibles == 0
    }
}

/// Ce qu'il faut savoir d'un morceau pour le comparer et le départager.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Fiche {
    pub id: i64,
    pub titre: String,
    pub chemin: String,
    pub duree_ms: i64,
    pub format: String,
    pub bitrate: Option<i64>,
    pub sample_rate: Option<i64>,
    /// Noms d'artistes normalisés, séparés par `|`.
    pub artistes: Option<String>,
    pub ecoutes: i64,
    pub aime: bool,
    pub a_des_paroles: bool,
}

impl Fiche {
    fn artistes(&self) -> BTreeSet<&str> {
        self.artistes
            .as_deref()
            .unwrap_or("")
            .split('|')
            .filter(|a| !a.is_empty())
            .collect()
    }
}

fn cle_de_paire(a: i64, b: i64) -> String {
    format!("{}-{}", a.min(b), a.max(b))
}

/// Les paires qui méritent qu'on écoute leur son.
///
/// Un artiste en commun, le même titre une fois le bruit retiré, les mêmes
/// indications de version, une durée voisine. Tout le reste est écarté sans
/// rien décoder : c'est ce qui permet de trier une bibliothèque de quatre mille
/// morceaux en quelques secondes.
pub fn paires_candidates(fiches: &[Fiche]) -> Vec<(usize, usize)> {
    let mut groupes: std::collections::HashMap<String, Vec<usize>> = Default::default();
    for (i, fiche) in fiches.iter().enumerate() {
        let cle = cle_titre(&fiche.titre);
        if !cle.is_empty() {
            groupes.entry(cle).or_default().push(i);
        }
    }

    let mut paires = Vec::new();
    for indices in groupes.values().filter(|g| g.len() > 1) {
        for (k, &i) in indices.iter().enumerate() {
            for &j in &indices[k + 1..] {
                let (a, b) = (&fiches[i], &fiches[j]);
                if (a.duree_ms - b.duree_ms).abs() > ECART_MAX_MS {
                    continue;
                }
                if a.artistes().is_disjoint(&b.artistes()) {
                    continue;
                }
                if marqueurs(&a.titre) != marqueurs(&b.titre) {
                    continue;
                }
                paires.push((i, j));
            }
        }
    }
    paires
}

fn sans_perte(format: &str) -> bool {
    matches!(
        format.to_ascii_lowercase().as_str(),
        "flac" | "alac" | "wav" | "aiff" | "aif"
    )
}

/// Lequel garder : le meilleur son d'abord, puis ce qui a le plus de vécu.
///
/// Un fichier sans perte bat tout fichier compressé ; à format égal, le débit
/// le plus haut. Ensuite seulement viennent les paroles, les écoutes et le
/// favori — qui, de toute façon, sont reportés sur le gardien. À égalité
/// parfaite, le plus ancien : c'est celui que l'historique connaît.
pub fn comparer(a: &Fiche, b: &Fiche) -> std::cmp::Ordering {
    (
        sans_perte(&a.format),
        a.bitrate.unwrap_or(0),
        a.sample_rate.unwrap_or(0),
        a.a_des_paroles,
        a.ecoutes,
        a.aime,
        std::cmp::Reverse(a.id),
    )
        .cmp(&(
            sans_perte(&b.format),
            b.bitrate.unwrap_or(0),
            b.sample_rate.unwrap_or(0),
            b.a_des_paroles,
            b.ecoutes,
            b.aime,
            std::cmp::Reverse(b.id),
        ))
}

/// Les groupes de doublons confirmés, par union des paires.
///
/// Trois copies A, B, C dont A~B et B~C forment un seul groupe : on n'en garde
/// qu'une, même si la comparaison directe A~C n'a pas eu lieu.
fn regrouper(nombre: usize, confirmees: &[(usize, usize)]) -> Vec<Vec<usize>> {
    let mut parent: Vec<usize> = (0..nombre).collect();
    fn racine(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for &(a, b) in confirmees {
        let (ra, rb) = (racine(&mut parent, a), racine(&mut parent, b));
        if ra != rb {
            parent[ra] = rb;
        }
    }
    let mut groupes: std::collections::HashMap<usize, Vec<usize>> = Default::default();
    for &(a, b) in confirmees {
        for i in [a, b] {
            let r = racine(&mut parent, i);
            let groupe = groupes.entry(r).or_default();
            if !groupe.contains(&i) {
                groupe.push(i);
            }
        }
    }
    groupes.into_values().collect()
}

static EN_COURS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct Garde;
impl Drop for Garde {
    fn drop(&mut self) {
        EN_COURS.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Trie les doublons de toute la bibliothèque, sans rien demander.
///
/// # Ce qui n'est jamais perdu
///
/// Le morceau écarté donne au gardien ses écoutes, son favori, sa place dans
/// les playlists, ses paroles, sa note et ses statistiques. Son fichier n'est
/// pas supprimé : il est rangé dans `_Doublons`, à côté de lui.
///
/// # Pourquoi il peut tourner souvent
///
/// Une paire jugée différente est retenue et n'est plus jamais réécoutée ; une
/// paire fusionnée disparaît d'elle-même. Après un import, seules les paires
/// nouvelles coûtent un décodage.
pub async fn trier(pool: &sqlx::SqlitePool, paths: &crate::core::PathResolver) -> crate::core::Result<RapportTri> {
    use std::sync::atomic::Ordering;

    // Lancé au démarrage, après chaque import, après chaque transfert : deux
    // passes simultanées fusionneraient deux fois la même copie.
    if EN_COURS
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Ok(RapportTri::default());
    }
    let _garde = Garde;

    let mut rapport = RapportTri::default();
    if !paths.is_library_online() {
        return Ok(rapport);
    }

    let fiches: Vec<Fiche> = sqlx::query_as(
        "SELECT t.id, t.title AS titre, t.relative_path AS chemin, t.duration_ms AS duree_ms,
                COALESCE(t.format, '') AS format, t.bitrate, t.sample_rate,
                (SELECT group_concat(a.normalized_name, '|') FROM track_artists ta
                   JOIN artists a ON a.id = ta.artist_id WHERE ta.track_id = t.id) AS artistes,
                (SELECT COUNT(*) FROM play_events e WHERE e.track_id = t.id) AS ecoutes,
                t.is_loved AS aime,
                (t.lyrics IS NOT NULL AND t.lyrics <> '') AS a_des_paroles
           FROM tracks t
          WHERE t.deleted_at IS NULL AND t.is_available = 1",
    )
    .fetch_all(pool)
    .await?;

    let mut jugees: BTreeSet<String> = crate::db::settings::get(pool, JUGEES)
        .await?
        .unwrap_or_default();

    let mut empreintes: std::collections::HashMap<i64, Option<Vec<u32>>> = Default::default();
    let mut confirmees = Vec::new();

    for (i, j) in paires_candidates(&fiches) {
        let (a, b) = (&fiches[i], &fiches[j]);
        let cle = cle_de_paire(a.id, b.id);
        if jugees.contains(&cle) {
            continue;
        }

        let mut lire = async |fiche: &Fiche| -> Option<Vec<u32>> {
            if let Some(connue) = empreintes.get(&fiche.id) {
                return connue.clone();
            }
            let chemin = paths.resolve(&fiche.chemin).ok()?;
            // Le décodage tient le processeur une fraction de seconde : hors
            // des fils asynchrones, pour ne pas figer le reste de l'application.
            let empreinte = tokio::task::spawn_blocking(move || {
                crate::identify::fingerprint::empreinte_brute(&chemin, 120.0)
                    .ok()
                    .map(|(e, _)| e)
            })
            .await
            .ok()
            .flatten();
            empreintes.insert(fiche.id, empreinte.clone());
            empreinte
        };

        let (ea, eb) = (lire(a).await, lire(b).await);
        let (Some(ea), Some(eb)) = (ea, eb) else {
            rapport.illisibles += 1;
            continue;
        };

        if similarite(&ea, &eb) >= SEUIL_DOUBLON {
            confirmees.push((i, j));
        } else {
            jugees.insert(cle);
            rapport.differents += 1;
        }
    }

    crate::db::settings::set(pool, JUGEES, &jugees).await?;

    for groupe in regrouper(fiches.len(), &confirmees) {
        let Some(&gardien) = groupe.iter().max_by(|&&x, &&y| comparer(&fiches[x], &fiches[y])) else {
            continue;
        };
        for &copie in groupe.iter().filter(|&&c| c != gardien) {
            match fusionner(pool, &fiches[gardien], &fiches[copie]).await {
                Ok(()) => {
                    rapport.fusionnes += 1;
                    tracing::info!(
                        garde = %fiches[gardien].chemin,
                        ecarte = %fiches[copie].chemin,
                        "doublon fusionné"
                    );
                    if let Ok(fichier) = paths.resolve(&fiches[copie].chemin) {
                        if fichier.is_file()
                            && crate::library::repair::set_aside_file(&fichier).is_ok()
                        {
                            rapport.fichiers_ecartes += 1;
                        }
                    }
                }
                Err(erreur) => tracing::warn!(%erreur, chemin = %fiches[copie].chemin, "fusion impossible"),
            }
        }
    }

    Ok(rapport)
}

/// Lance un tri sans attendre son résultat.
///
/// Après un import, l'utilisateur n'a pas à patienter : le tri passe derrière,
/// et une passe déjà en cours absorbe la demande (voir la garde de `trier`).
pub fn trier_en_arriere_plan(pool: sqlx::SqlitePool, paths: crate::core::PathResolver) {
    tokio::spawn(async move {
        match trier(&pool, &paths).await {
            Ok(rapport) if !rapport.est_vide() => tracing::info!(
                fusionnes = rapport.fusionnes,
                ecartes = rapport.fichiers_ecartes,
                differents = rapport.differents,
                illisibles = rapport.illisibles,
                "doublons triés"
            ),
            Ok(_) => {}
            Err(erreur) => tracing::warn!(%erreur, "tri des doublons impossible"),
        }
    });
}

/// Les identifiants des morceaux que le tri n'a pas su trancher, par paire.
///
/// Ce sont les seules que l'interface montre encore : une paire fusionnée a
/// disparu, une paire jugée différente est retenue. Il ne reste que celles
/// dont un fichier n'a pas pu être écouté — hors ligne, abîmé.
pub async fn indecises(pool: &sqlx::SqlitePool) -> crate::core::Result<Vec<(Fiche, Fiche)>> {
    let fiches: Vec<Fiche> = sqlx::query_as(
        "SELECT t.id, t.title AS titre, t.relative_path AS chemin, t.duration_ms AS duree_ms,
                COALESCE(t.format, '') AS format, t.bitrate, t.sample_rate,
                (SELECT group_concat(a.normalized_name, '|') FROM track_artists ta
                   JOIN artists a ON a.id = ta.artist_id WHERE ta.track_id = t.id) AS artistes,
                (SELECT COUNT(*) FROM play_events e WHERE e.track_id = t.id) AS ecoutes,
                t.is_loved AS aime,
                (t.lyrics IS NOT NULL AND t.lyrics <> '') AS a_des_paroles
           FROM tracks t
          WHERE t.deleted_at IS NULL",
    )
    .fetch_all(pool)
    .await?;
    let jugees: BTreeSet<String> = crate::db::settings::get(pool, JUGEES)
        .await?
        .unwrap_or_default();

    Ok(paires_candidates(&fiches)
        .into_iter()
        .filter(|&(i, j)| !jugees.contains(&cle_de_paire(fiches[i].id, fiches[j].id)))
        .map(|(i, j)| (fiches[i].clone(), fiches[j].clone()))
        .collect())
}

/// Reporte tout ce que la copie porte sur le gardien, puis retire la copie.
///
/// Dans une seule transaction : une coupure au milieu ne doit laisser ni des
/// écoutes orphelines, ni un morceau à moitié fusionné.
async fn fusionner(pool: &sqlx::SqlitePool, gardien: &Fiche, copie: &Fiche) -> crate::core::Result<()> {
    let (g, c) = (gardien.id, copie.id);
    let mut tx = pool.begin().await?;

    // Les statistiques s'additionnent ; la complétion moyenne se pondère par
    // le nombre d'écoutes de chacun.
    sqlx::query(
        "UPDATE track_stats AS k SET
             play_count        = k.play_count + c.play_count,
             completed_count   = k.completed_count + c.completed_count,
             skip_count        = k.skip_count + c.skip_count,
             early_skip_count  = k.early_skip_count + c.early_skip_count,
             total_listened_ms = k.total_listened_ms + c.total_listened_ms,
             avg_completion    = CASE WHEN k.play_count + c.play_count = 0 THEN k.avg_completion
                                      ELSE (k.avg_completion * k.play_count + c.avg_completion * c.play_count)
                                           / (k.play_count + c.play_count) END,
             first_played_at   = MIN(COALESCE(k.first_played_at, c.first_played_at),
                                     COALESCE(c.first_played_at, k.first_played_at)),
             last_played_at    = MAX(COALESCE(k.last_played_at, 0), COALESCE(c.last_played_at, 0)),
             affinity_score    = MAX(k.affinity_score, c.affinity_score)
           FROM track_stats AS c
          WHERE k.track_id = ? AND c.track_id = ?",
    )
    .bind(g)
    .bind(c)
    .execute(&mut *tx)
    .await?;

    sqlx::query("UPDATE play_events SET track_id = ? WHERE track_id = ?")
        .bind(g)
        .bind(c)
        .execute(&mut *tx)
        .await?;

    // Une playlist qui contenait déjà le gardien ne le reçoit pas une seconde
    // fois ; les autres le reçoivent à la place exacte de la copie.
    sqlx::query(
        "UPDATE playlist_tracks SET track_id = ?1
          WHERE track_id = ?2
            AND playlist_id NOT IN (SELECT playlist_id FROM playlist_tracks WHERE track_id = ?1)",
    )
    .bind(g)
    .bind(c)
    .execute(&mut *tx)
    .await?;

    // Favori, paroles, note : la copie ne comble que ce qui manque au gardien.
    sqlx::query(
        "UPDATE tracks SET
             is_loved = MAX(tracks.is_loved, c.is_loved),
             loved_at = CASE WHEN tracks.is_loved = 0 AND c.is_loved = 1 THEN c.loved_at ELSE tracks.loved_at END,
             lyrics   = COALESCE(NULLIF(tracks.lyrics, ''), c.lyrics),
             rating   = COALESCE(tracks.rating, c.rating),
             note     = COALESCE(NULLIF(tracks.note, ''), c.note)
           FROM tracks AS c
          WHERE tracks.id = ? AND c.id = ?",
    )
    .bind(g)
    .bind(c)
    .execute(&mut *tx)
    .await?;

    // Les enchaînements écoutés suivent le gardien ; ceux qui existent déjà
    // pour lui restent tels quels, et la cascade emporte le reste.
    for colonne in ["from_track_id", "to_track_id"] {
        sqlx::query(&format!(
            "UPDATE OR IGNORE track_transitions SET {colonne} = ? WHERE {colonne} = ?"
        ))
        .bind(g)
        .bind(c)
        .execute(&mut *tx)
        .await?;
    }

    // Un autre appareil qui connaît ce morceau sous le chemin de la copie ne
    // doit pas le croire manquant ici et le renvoyer à chaque synchronisation.
    sqlx::query("INSERT OR REPLACE INTO sync_alias (remote_path, local_path, at) VALUES (?, ?, ?)")
        .bind(&copie.chemin)
        .bind(&gardien.chemin)
        .bind(crate::core::now_ms())
        .execute(&mut *tx)
        .await?;

    // Plus aucune écoute ne la référence : la ligne peut partir, et la
    // cascade emporte ses artistes, genres, analyses et restes de playlists.
    sqlx::query("DELETE FROM tracks WHERE id = ?")
        .bind(c)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fiche(id: i64, titre: &str, artistes: &str, duree_s: i64) -> Fiche {
        Fiche {
            id,
            titre: titre.to_string(),
            chemin: format!("{id}.mp3"),
            duree_ms: duree_s * 1000,
            format: "mp3".to_string(),
            bitrate: Some(128),
            sample_rate: Some(44_100),
            artistes: Some(artistes.to_string()),
            ecoutes: 0,
            aime: false,
            a_des_paroles: false,
        }
    }

    #[test]
    fn deux_artistes_differents_ne_sont_jamais_candidats() {
        // Le défaut de l'ancien panneau : « Alicante » de Karmen et celui de
        // Gambino lui semblaient un doublon.
        let fiches = [fiche(1, "Alicante", "karmen", 178), fiche(2, "ALICANTE", "gambino", 180)];
        assert!(paires_candidates(&fiches).is_empty());
    }

    #[test]
    fn un_featuring_ne_separe_pas_deux_copies() {
        let fiches = [
            fiche(1, "BODIES (feat. Damso)", "gazo|damso", 160),
            fiche(2, "BODIES", "gazo", 160),
        ];
        assert_eq!(paires_candidates(&fiches), vec![(0, 1)]);
    }

    #[test]
    fn une_version_live_n_est_pas_candidate() {
        let fiches = [fiche(1, "Monde", "damso", 200), fiche(2, "Monde (Live)", "damso", 201)];
        assert!(paires_candidates(&fiches).is_empty());
    }

    #[test]
    fn trop_d_ecart_de_duree_c_est_une_autre_coupe() {
        let fiches = [fiche(1, "Take My Breath", "the weeknd", 220), fiche(2, "Take My Breath", "the weeknd", 338)];
        assert!(paires_candidates(&fiches).is_empty());
    }

    #[test]
    fn le_meilleur_son_l_emporte() {
        let mut faible = fiche(1, "Fonceder", "mz", 191);
        let mut fort = fiche(2, "Fonceder", "mz", 195);
        faible.ecoutes = 40;
        faible.aime = true;
        fort.bitrate = Some(320);
        // Les écoutes et le favori passeront sur le gardien : le son décide.
        assert_eq!(comparer(&fort, &faible), std::cmp::Ordering::Greater);

        let mut flac = fiche(3, "Fonceder", "mz", 191);
        flac.format = "flac".to_string();
        flac.bitrate = Some(0);
        assert_eq!(comparer(&flac, &fort), std::cmp::Ordering::Greater);
    }

    #[test]
    fn a_egalite_le_plus_ancien_reste() {
        let ancien = fiche(1, "X", "a", 100);
        let recent = fiche(9, "X", "a", 100);
        assert_eq!(comparer(&ancien, &recent), std::cmp::Ordering::Greater);
    }

    #[test]
    fn trois_copies_liees_forment_un_seul_groupe() {
        let groupes = regrouper(4, &[(0, 1), (1, 2)]);
        assert_eq!(groupes.len(), 1);
        let mut groupe = groupes[0].clone();
        groupe.sort();
        assert_eq!(groupe, vec![0, 1, 2]);
    }

    /// La fusion, sur une vraie base : rien de ce que portait la copie ne se
    /// perd — écoutes, statistiques, favori, paroles, place en playlist.
    #[tokio::test]
    async fn la_fusion_ne_perd_rien() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::db::connect(&dir.path().join("t.db")).await.unwrap();
        crate::db::migrate(&pool).await.unwrap();

        for (id, chemin) in [(1, "MZ/a/Fonceder (2).mp3"), (2, "MZ/b/Fonceder.mp3")] {
            sqlx::query(
                "INSERT INTO tracks (id, title, normalized_title, duration_ms, relative_path,
                                     file_size, content_hash, format, added_at)
                 VALUES (?, 'Fonceder', 'fonceder', 191000, ?, 1, ?, 'mp3', 0)",
            )
            .bind(id)
            .bind(chemin)
            .bind(format!("h{id}"))
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query("INSERT INTO track_stats (track_id, play_count, total_listened_ms) VALUES (?, ?, ?)")
                .bind(id)
                .bind(if id == 2 { 2 } else { 1 })
                .bind(if id == 2 { 300_000 } else { 100_000 })
                .execute(&pool)
                .await
                .unwrap();
        }
        // La copie (2) est aimée, a des paroles, est dans une playlist et a
        // deux écoutes ; le gardien (1) n'a rien de tout ça, sauf une écoute.
        sqlx::query("UPDATE tracks SET is_loved = 1, loved_at = 42, lyrics = '[00:01]la' WHERE id = 2")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO listening_sessions (id, started_at, total_listened_ms) VALUES ('s', 0, 0)")
            .execute(&pool)
            .await
            .unwrap();
        for piste in [2, 2, 1] {
            sqlx::query(
                "INSERT INTO play_events (track_id, session_id, started_at, listened_ms, duration_ms,
                                          completion, end_reason, skip_at_ms, was_manual_selection,
                                          hour_local, weekday, is_weekend)
                 VALUES (?, 's', 0, 100000, 191000, 1.0, 'completed', NULL, 1, 12, 1, 0)",
            )
            .bind(piste)
            .execute(&pool)
            .await
            .unwrap();
        }
        sqlx::query("INSERT INTO playlists (id, name, created_at, updated_at) VALUES (1, 'P', 0, 0)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO playlist_tracks (playlist_id, track_id, position, added_at) VALUES (1, 2, 0, 0)")
            .execute(&pool)
            .await
            .unwrap();

        let mut gardien = fiche(1, "Fonceder", "mz", 191);
        gardien.chemin = "MZ/a/Fonceder (2).mp3".to_string();
        let mut copie = fiche(2, "Fonceder", "mz", 191);
        copie.chemin = "MZ/b/Fonceder.mp3".to_string();
        fusionner(&pool, &gardien, &copie).await.unwrap();

        let reste: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tracks WHERE id = 2")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(reste, 0, "la copie a quitté la bibliothèque");

        let ecoutes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM play_events WHERE track_id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(ecoutes, 3, "les écoutes de la copie suivent le gardien");

        let (compte, temps): (i64, i64) =
            sqlx::query_as("SELECT play_count, total_listened_ms FROM track_stats WHERE track_id = 1")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!((compte, temps), (3, 400_000), "les statistiques s'additionnent");

        let (aime, depuis, paroles): (bool, Option<i64>, Option<String>) =
            sqlx::query_as("SELECT is_loved, loved_at, lyrics FROM tracks WHERE id = 1")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(aime);
        assert_eq!(depuis, Some(42));
        assert_eq!(paroles.as_deref(), Some("[00:01]la"));

        let en_playlist: i64 =
            sqlx::query_scalar("SELECT track_id FROM playlist_tracks WHERE playlist_id = 1")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(en_playlist, 1, "la playlist garde sa place, avec le gardien");

        let alias: String = sqlx::query_scalar("SELECT local_path FROM sync_alias WHERE remote_path = ?")
            .bind("MZ/b/Fonceder.mp3")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(alias, "MZ/a/Fonceder (2).mp3");
    }

    #[test]
    fn le_bruit_disparait_du_titre() {
        let base = cle_titre("Albiceleste");
        for variante in [
            "ALBICELESTE",
            "Albiceleste (feat. Josman)",
            "Albiceleste [feat. Josman]",
            "Albiceleste feat. Josman",
            "Albiceleste - Remastered 2011",
            "Albiceleste (Remastered)",
            "Albicéleste",
        ] {
            assert_eq!(cle_titre(variante), base, "{variante}");
        }
    }

    #[test]
    fn une_suite_reste_un_autre_titre() {
        assert_ne!(cle_titre("Bruxelles vie Pt. 2"), cle_titre("Bruxelles vie"));
    }

    #[test]
    fn les_versions_sont_reperees() {
        assert!(marqueurs("Albiceleste").is_empty());
        assert_eq!(marqueurs("Albiceleste (Live à Bercy)"), BTreeSet::from(["live"]));
        assert_eq!(marqueurs("Song - RMX"), BTreeSet::from(["remix"]));
        assert_eq!(marqueurs("Song (Slowed + Reverb)"), BTreeSet::from(["slowed"]));
        assert_eq!(marqueurs("Song (Version acoustique)"), BTreeSet::from(["acoustique"]));
        assert!(marqueurs("Song (Sped Up)").contains("accelere"));
    }

    #[test]
    fn deux_empreintes_identiques_se_recouvrent() {
        let empreinte: Vec<u32> = (0..800u32).map(|i| i.wrapping_mul(2_654_435_761)).collect();
        assert!(similarite(&empreinte, &empreinte) > 0.9);
    }

    /// La mesure qui a fixé les seuils, sur la vraie bibliothèque.
    ///
    /// Lancée à la main seulement, en lecture seule :
    /// `ONZER_DB=… ONZER_RACINE=… cargo test --lib mesurer -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "mesure sur la vraie bibliothèque"]
    async fn mesurer_sur_la_vraie_bibliotheque() {
        use std::collections::HashMap;

        let base = std::env::var("ONZER_DB").expect("ONZER_DB");
        let racine = std::path::PathBuf::from(std::env::var("ONZER_RACINE").expect("ONZER_RACINE"));
        let options = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&base)
            .read_only(true);
        let pool = sqlx::SqlitePool::connect_with(options).await.expect("base");

        // id, titre, chemin, durée, débit, artistes.
        type Ligne = (i64, String, String, i64, Option<i64>, Option<String>);
        let lignes: Vec<Ligne> = sqlx::query_as(
            "SELECT t.id, t.title, t.relative_path, t.duration_ms, t.bitrate,
                    (SELECT group_concat(a.normalized_name, '|') FROM track_artists ta
                       JOIN artists a ON a.id = ta.artist_id WHERE ta.track_id = t.id)
               FROM tracks t
              WHERE t.deleted_at IS NULL AND t.is_available = 1",
        )
        .fetch_all(&pool)
        .await
        .expect("lecture");

        let mut groupes: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, ligne) in lignes.iter().enumerate() {
            groupes.entry(cle_titre(&ligne.1)).or_default().push(i);
        }

        let mut empreintes: HashMap<i64, Option<Vec<u32>>> = HashMap::new();
        let mut empreinte = |id: i64, chemin: &str| -> Option<Vec<u32>> {
            empreintes
                .entry(id)
                .or_insert_with(|| {
                    crate::identify::fingerprint::empreinte_brute(&racine.join(chemin), 120.0)
                        .ok()
                        .map(|(e, _)| e)
                })
                .clone()
        };

        let mut paires = 0;
        for indices in groupes.values().filter(|g| g.len() > 1) {
            for (k, &i) in indices.iter().enumerate() {
                for &j in &indices[k + 1..] {
                    let (a, b) = (&lignes[i], &lignes[j]);
                    let artistes_a: BTreeSet<&str> =
                        a.5.as_deref().unwrap_or("").split('|').filter(|x| !x.is_empty()).collect();
                    let artistes_b: BTreeSet<&str> =
                        b.5.as_deref().unwrap_or("").split('|').filter(|x| !x.is_empty()).collect();
                    if artistes_a.is_disjoint(&artistes_b) {
                        continue;
                    }
                    let ecart = (a.3 - b.3).abs();
                    let (ma, mb) = (marqueurs(&a.1), marqueurs(&b.1));
                    let sim = match (empreinte(a.0, &a.2), empreinte(b.0, &b.2)) {
                        (Some(ea), Some(eb)) => format!("{:.2}", similarite(&ea, &eb)),
                        _ => "—".to_string(),
                    };
                    paires += 1;
                    println!(
                        "{sim:>5}  Δ{:>3}s  {:?}|{:?}  {} [{}k]  ⟷  {} [{}k]",
                        ecart / 1000,
                        ma,
                        mb,
                        a.2,
                        a.4.unwrap_or(0),
                        b.2,
                        b.4.unwrap_or(0)
                    );
                }
            }
        }
        println!("{paires} paires candidates");
    }

    #[test]
    fn deux_empreintes_sans_rapport_ne_se_recouvrent_pas() {
        let a: Vec<u32> = (0..800u32).map(|i| i.wrapping_mul(2_654_435_761)).collect();
        let b: Vec<u32> = (0..800u32).map(|i| i.wrapping_mul(40_503).rotate_left(7) ^ 0xDEAD_BEEF).collect();
        assert!(similarite(&a, &b) < 0.2);
    }
}

#[cfg(test)]
mod sonde {
    /// Sonde ponctuelle : le détail de la comparaison pour deux fichiers.
    #[test]
    #[ignore = "sonde manuelle"]
    fn sonder_deux_fichiers() {
        let a = std::env::var("SONDE_A").expect("SONDE_A");
        let b = std::env::var("SONDE_B").expect("SONDE_B");
        let (ea, da) = crate::identify::fingerprint::empreinte_brute(std::path::Path::new(&a), 120.0).unwrap();
        let (eb, db) = crate::identify::fingerprint::empreinte_brute(std::path::Path::new(&b), 120.0).unwrap();
        println!("longueurs {} / {}  durées {da:.1}s / {db:.1}s", ea.len(), eb.len());
        let config = rusty_chromaprint::Configuration::preset_test2();
        match rusty_chromaprint::match_fingerprints(&ea, &eb, &config) {
            Ok(segments) => {
                for s in &segments {
                    println!("segment o1={} o2={} n={} score={:.2}", s.offset1, s.offset2, s.items_count, s.score);
                }
                println!("{} segments", segments.len());
            }
            Err(e) => println!("ERREUR {e:?}"),
        }
        let bits: f64 = ea.iter().zip(&eb).map(|(x, y)| (x ^ y).count_ones() as f64).sum::<f64>()
            / ea.len().min(eb.len()) as f64;
        println!("écart moyen bit à bit sans alignement : {bits:.2} / 32");
    }
}
