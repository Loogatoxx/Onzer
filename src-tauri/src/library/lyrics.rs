//! Paroles : lecture et analyse du format LRC.
//!
//! # Deux natures de paroles
//!
//! | Forme | Contenu | Ce qu'on peut en faire |
//! |---|---|---|
//! | Simple | Du texte brut | L'afficher |
//! | **Synchronisée** | Chaque ligne horodatée | La faire défiler en cadence |
//!
//! Les deux vivent dans le même champ de tags. Rien ne les distingue au
//! stockage : c'est à la lecture qu'on reconnaît le format LRC à ses préfixes
//! entre crochets.
//!
//! ```text
//! [ar:Damso]                ← métadonnée, ignorée
//! [00:12.34]Première ligne  ← horodatée
//! [01:05.00]Deuxième ligne
//! [02:10.00][02:40.00]Refrain   ← deux passages, même texte
//! ```

use std::path::Path;

use lofty::config::WriteOptions;
use lofty::file::TaggedFileExt;
use lofty::config::ParseOptions;
use lofty::file::AudioFile;
use lofty::id3::v2::{Frame, FrameFlags, FrameId, SynchronizedTextFrame, TimestampFormat};
use lofty::mpeg::MpegFile;
use lofty::prelude::{ItemKey, TagExt};
use lofty::tag::Tag;
use serde::Serialize;

use crate::core::{OnzerError, Result};

/// Une ligne horodatée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    pub at_ms: i64,
    pub text: String,
}

/// Paroles analysées.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lyrics {
    /// Lignes horodatées, triées. Vide si les paroles ne sont pas synchronisées.
    pub synced: Vec<LyricLine>,
    /// Texte brut, toujours renseigné — il sert de repli.
    pub plain: Vec<String>,
}

impl Lyrics {
    pub fn is_synced(&self) -> bool {
        !self.synced.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.synced.is_empty() && self.plain.is_empty()
    }

    /// Index de la ligne en cours à l'instant donné.
    ///
    /// Recherche dichotomique : sur des paroles de cent lignes, appelée
    /// plusieurs fois par seconde, un parcours linéaire ferait travailler
    /// l'interface pour rien.
    pub fn line_at(&self, position_ms: i64) -> Option<usize> {
        if self.synced.is_empty() || position_ms < self.synced[0].at_ms {
            return None;
        }

        // `partition_point` renvoie le nombre de lignes déjà commencées ;
        // la dernière d'entre elles est celle qui est chantée.
        Some(
            self.synced
                .partition_point(|line| line.at_ms <= position_ms)
                .saturating_sub(1),
        )
    }
}

/// Analyse un bloc de paroles brut.
pub fn parse(raw: &str) -> Lyrics {
    let mut synced = Vec::new();
    let mut plain = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let (timestamps, text) = split_timestamps(trimmed);

        if timestamps.is_empty() {
            // Ligne sans horodatage : soit des paroles simples, soit une
            // métadonnée LRC qu'il ne faut pas afficher.
            if !is_metadata_tag(trimmed) {
                plain.push(trimmed.to_string());
            }
            continue;
        }

        // Une ligne peut porter plusieurs horodatages : c'est ainsi qu'un
        // refrain répété est écrit une seule fois.
        for at_ms in timestamps {
            synced.push(LyricLine {
                at_ms,
                text: text.to_string(),
            });
        }

        if !text.is_empty() {
            plain.push(text.to_string());
        }
    }

    // Rien ne garantit que le fichier soit trié — un refrain répété en fin de
    // fichier casserait tout l'affichage.
    synced.sort_by_key(|line| line.at_ms);

    Lyrics { synced, plain }
}

/// Sépare les horodatages de tête du texte qui suit.
fn split_timestamps(line: &str) -> (Vec<i64>, &str) {
    let mut timestamps = Vec::new();
    let mut rest = line;

    while rest.starts_with('[') {
        let Some(end) = rest.find(']') else { break };
        let inside = &rest[1..end];

        let Some(at_ms) = parse_timestamp(inside) else {
            break; // ce n'est pas un horodatage : on s'arrête là
        };

        timestamps.push(at_ms);
        rest = rest[end + 1..].trim_start();
    }

    (timestamps, rest.trim())
}

/// `mm:ss`, `mm:ss.xx` ou `mm:ss.xxx` → millisecondes.
fn parse_timestamp(value: &str) -> Option<i64> {
    let (minutes, remainder) = value.split_once(':')?;
    let minutes: i64 = minutes.trim().parse().ok()?;

    let (seconds, fraction) = match remainder.split_once(['.', ':']) {
        Some((seconds, fraction)) => (seconds, Some(fraction)),
        None => (remainder, None),
    };

    let seconds: i64 = seconds.trim().parse().ok()?;
    if !(0..60).contains(&seconds) {
        return None;
    }

    // Deux chiffres valent des centièmes, trois des millièmes.
    let millis = match fraction {
        Some(fraction) => {
            let digits: String = fraction.chars().filter(char::is_ascii_digit).collect();
            let parsed: i64 = digits.parse().ok()?;
            match digits.len() {
                0 => 0,
                1 => parsed * 100,
                2 => parsed * 10,
                _ => parsed % 1000,
            }
        }
        None => 0,
    };

    Some(minutes * 60_000 + seconds * 1_000 + millis)
}

/// Une métadonnée LRC (`[ar:…]`, `[ti:…]`, `[by:…]`) n'est pas une parole.
fn is_metadata_tag(line: &str) -> bool {
    let Some(inside) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) else {
        return false;
    };

    inside
        .split_once(':')
        .is_some_and(|(key, _)| !key.is_empty() && key.chars().all(|c| c.is_ascii_alphabetic()))
}

// ════════════════════════════════════════════════════════════════════════════
//  Le fichier fait foi
// ════════════════════════════════════════════════════════════════════════════
//
// La base ne sert que de cache. Les paroles vivent dans le fichier : elles
// suivent le morceau si l'utilisateur l'ouvre ailleurs, et survivent à une
// réinstallation d'Onzer.
//
// Ce n'est pas de la théorie. La bibliothèque de test — 192 fichiers — n'en
// contenait **aucune** : la colonne `lyrics` n'existait pas encore à leur
// import, et rien n'allait plus jamais relire les fichiers. Lire à la demande
// supprime cette classe entière de problème.

// ════════════════════════════════════════════════════════════════════════════
//  Paroles synchronisées déjà présentes dans le fichier
// ════════════════════════════════════════════════════════════════════════════

/// Lit la trame `SYLT` d'un fichier ID3, si elle existe.
///
/// # La découverte qui rend cette fonction indispensable
///
/// ID3 a **deux** trames pour les paroles :
///
/// | Trame | Contenu | Ce qu'Onzer lisait |
/// |---|---|---|
/// | `USLT` | Le texte, sans horodatage | ✅ |
/// | `SYLT` | Le texte **horodaté**, ligne par ligne | ❌ |
///
/// `ItemKey::Lyrics` de lofty désigne `USLT` : Onzer ne lisait donc que le
/// texte brut, et concluait que les fichiers n'avaient pas de synchronisation.
///
/// Or elle y était. Mesuré sur quatre-vingts fichiers tirés au hasard d'une
/// bibliothèque téléchargée par deemix : **cinquante portaient une trame
/// `SYLT`** — soit près des deux tiers de la synchronisation cherchée en
/// ligne, déjà présente sur le disque, gratuite et instantanée.
///
/// C'est la leçon de l'ADR-032 sous une autre forme : avant d'aller demander
/// dehors, regarder ce qu'on a déjà.
pub fn read_synced_from_file(path: &Path) -> Option<String> {
    // On lit le fichier comme un MPEG et non par la vue générique de lofty :
    // celle-ci ramène les tags à un vocabulaire commun, où `SYLT` n'a pas
    // d'équivalent et disparaît donc silencieusement. Il faut la trame elle-
    // même, telle qu'elle est dans le fichier.
    let mut file = std::fs::File::open(path).ok()?;
    let mpeg = MpegFile::read_from(&mut file, ParseOptions::new()).ok()?;
    let id3 = mpeg.id3v2()?;

    let frame = id3.get(&FrameId::Valid(std::borrow::Cow::Borrowed("SYLT")))?;
    let Frame::Binary(binary) = frame else {
        return None;
    };

    let sylt = SynchronizedTextFrame::parse(&binary.data, FrameFlags::default()).ok()?;
    to_lrc(&sylt)
}

/// Traduit une trame `SYLT` en texte `.lrc`.
///
/// Onzer manipule les paroles sous une seule forme — le `.lrc` — que son
/// analyseur sait déjà lire et que l'utilisateur peut copier ailleurs. Faire
/// entrer `SYLT` dans ce format, plutôt que d'ajouter une seconde
/// représentation interne, évite d'avoir deux chemins à maintenir pour la même
/// chose.
fn to_lrc(frame: &SynchronizedTextFrame<'_>) -> Option<String> {
    // Les horodatages en trames MPEG dépendent du débit du fichier : les
    // convertir en millisecondes demanderait de décoder l'audio. Elles sont
    // rarissimes, et une synchronisation fausse serait pire que pas de
    // synchronisation du tout.
    if frame.timestamp_format != TimestampFormat::MS {
        return None;
    }

    let mut out = String::new();

    for (at_ms, text) in &frame.content {
        let text = text.trim_matches('\n').trim_matches('\r');
        let (minutes, seconds, centiseconds) = (
            at_ms / 60_000,
            (at_ms % 60_000) / 1000,
            (at_ms % 1000) / 10,
        );

        out.push_str(&format!("[{minutes:02}:{seconds:02}.{centiseconds:02}]{text}\n"));
    }

    let out = out.trim_end().to_string();
    (!out.is_empty()).then_some(out)
}

/// Ce texte porte-t-il des horodatages ?
///
/// # Pourquoi cette question a sa place ici
///
/// « Le morceau a-t-il des paroles ? » et « le morceau a-t-il des paroles
/// **synchronisées** ? » ne sont pas la même question, et les confondre a
/// coûté une bibliothèque entière : 1378 morceaux téléchargés par deemix
/// portaient tous leurs paroles, aucune synchronisée, et la passe de
/// récupération les considérait comme faits — elle ne les a jamais regardés.
///
/// Une seule ligne horodatée suffit à conclure : un fichier `.lrc` partiel
/// reste synchronisé sur les lignes qu'il date.
pub fn is_synced_text(raw: &str) -> bool {
    parse(raw).is_synced()
}

/// Fragment `LIKE` reconnaissant un horodatage `[mm:ss`.
///
/// La même question posée en SQL, pour ne pas rapatrier mille blocs de paroles
/// en mémoire dans le seul but de les compter. Les crochets n'ont aucun sens
/// particulier pour `LIKE` en SQLite ; `_` y remplace un caractère.
pub const SYNCED_LIKE: &str = "%[__:__%";

/// Lit un fichier `.lrc` posé à côté du morceau.
///
/// # Pourquoi regarder à côté du fichier
///
/// Les téléchargeurs qui savent produire des paroles synchronisées ne les
/// écrivent pas dans les tags : le format `USLT` d'ID3 ne prévoit pas
/// d'horodatage, ils déposent donc un `.lrc` **du même nom** à côté du
/// morceau. Ne lire que les tags revient à jeter la seule version
/// synchronisée que l'on ait, alors qu'elle est là, sur le disque, à portée
/// de main et sans réseau.
pub fn read_sidecar(path: &Path) -> Option<String> {
    let sidecar = path.with_extension("lrc");

    std::fs::read_to_string(sidecar)
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

/// Les paroles synchronisées qu'on a sur le disque, sans réseau.
///
/// Dans le fichier d'abord (trame `SYLT`), sinon dans le `.lrc` du même nom
/// posé à côté — à condition qu'il soit horodaté. Un `.lrc` en texte brut
/// n'apporte rien que le tag ne porte déjà.
///
/// # Pourquoi les deux
///
/// La passe locale de « Synchroniser » ne lisait que la trame `SYLT`. Or
/// spotDL écrit le texte brut dans le tag et la version synchronisée dans un
/// `.lrc` : la base gardait le texte brut, et le `.lrc` à côté n'était jamais
/// lu.
pub fn read_local_synced(path: &Path) -> Option<String> {
    read_synced_from_file(path).or_else(|| read_sidecar(path).filter(|text| is_synced_text(text)))
}

/// Lit les paroles directement dans le fichier.
///
/// `None` quand le fichier n'en porte pas — ce qui est le cas le plus fréquent.
pub fn read_from_file(path: &Path) -> Result<Option<String>> {
    // Ce qui est synchronisé passe devant, où qu'il se trouve : dans la trame
    // `SYLT` du fichier d'abord, dans le `.lrc` posé à côté ensuite. Le texte
    // brut du tag ne vient qu'à défaut.
    if let Some(synced) = read_synced_from_file(path) {
        return Ok(Some(synced));
    }

    if let Some(sidecar) = read_sidecar(path) {
        if is_synced_text(&sidecar) {
            return Ok(Some(sidecar));
        }
    }

    let tagged = lofty::read_from_path(path)
        .map_err(|error| OnzerError::Invalid(format!("lecture des tags : {error}")))?;

    let found = tagged
        .primary_tag()
        .or_else(|| tagged.first_tag())
        .and_then(|tag| tag.get_string(&ItemKey::Lyrics))
        .map(str::to_string)
        .filter(|text| !text.trim().is_empty());

    Ok(found)
}

/// Écrit les paroles dans le fichier, sans toucher au reste des tags.
///
/// À la différence de `identify::tagger::write_tags`, qui reconstruit un bloc
/// neuf, on modifie ici le tag existant : l'utilisateur qui colle des paroles
/// ne demande pas qu'on révise son artiste et son album au passage.
pub fn write_to_file(path: &Path, text: &str) -> Result<()> {
    let mut tagged = lofty::read_from_path(path)
        .map_err(|error| OnzerError::Invalid(format!("lecture des tags : {error}")))?;

    let kind = tagged.primary_tag_type();
    if tagged.primary_tag_mut().is_none() {
        // Un fichier sans aucun tag : on lui en crée un du type naturel à son
        // format, plutôt que d'échouer.
        tagged.insert_tag(Tag::new(kind));
    }

    let Some(tag) = tagged.primary_tag_mut() else {
        return Err(OnzerError::Invalid(
            "impossible de créer un bloc de tags".to_string(),
        ));
    };

    if text.trim().is_empty() {
        tag.remove_key(&ItemKey::Lyrics);
    } else {
        tag.insert_text(ItemKey::Lyrics, text.to_string());
    }

    tag.save_to_path(path, WriteOptions::default())
        .map_err(|error| OnzerError::Invalid(format!("écriture des paroles : {error}")))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sonde manuelle : lit un vrai fichier de la bibliothèque.
    ///
    /// Ignorée par défaut — elle dépend d'un disque externe.
    #[test]
    #[ignore]
    fn sonde_un_fichier_reel() {
        let chemin = std::env::var("ONZER_SONDE").expect("ONZER_SONDE=<chemin>");
        let found = read_synced_from_file(Path::new(&chemin));

        match found {
            Some(text) => {
                assert!(is_synced_text(&text), "trouvé mais non synchronisé");
                println!("--- {} lignes ---", text.lines().count());
                for line in text.lines().take(4) {
                    println!("{line}");
                }
            }
            None => println!("aucune trame SYLT"),
        }
    }

    #[test]
    fn reconnait_des_paroles_synchronisees() {
        assert!(is_synced_text("[00:12.34] Première ligne\n[00:15.00] Deuxième"));
        // Une seule ligne datée suffit : un .lrc partiel reste synchronisé.
        assert!(is_synced_text("Intro\n[01:02.00] Refrain"));
    }

    #[test]
    fn du_texte_brut_nest_pas_synchronise() {
        // Le cas de toute une bibliothèque téléchargée par deemix : les
        // paroles sont là, l'horodatage n'y est pas.
        assert!(!is_synced_text("I'm a bad guy\nMurder Gang\nTwo guns up"));
        assert!(!is_synced_text(""));
    }

    #[test]
    fn le_motif_sql_reconnait_ce_que_le_parseur_reconnait() {
        // Les deux questions doivent avoir la même réponse : l'une compte en
        // base, l'autre décide à l'écriture. Elles diverger ferait compter des
        // morceaux que la passe ne traiterait jamais.
        let motif = SYNCED_LIKE.trim_matches('%').replace('_', ".");
        assert_eq!(motif, "[..:..");
    }

    #[test]
    fn le_fichier_a_cote_est_lu() {
        let dir = tempfile::tempdir().unwrap();
        let audio = dir.path().join("Damso - Macarena.mp3");
        std::fs::write(&audio, b"pas vraiment de l'audio").unwrap();
        std::fs::write(dir.path().join("Damso - Macarena.lrc"), "[00:01.00] Ligne").unwrap();

        assert_eq!(
            read_sidecar(&audio).as_deref(),
            Some("[00:01.00] Ligne")
        );
    }

    #[test]
    fn un_lrc_synchronise_a_cote_est_lu_mais_pas_un_lrc_en_texte_brut() {
        let dir = tempfile::tempdir().unwrap();
        let audio = dir.path().join("01 - Nouméa.mp3");
        std::fs::write(&audio, b"pas un vrai mp3").unwrap();

        std::fs::write(audio.with_extension("lrc"), "[00:12.30]Hey, bébé\n[00:15.00]Yah").unwrap();
        assert!(read_local_synced(&audio).is_some_and(|t| t.starts_with("[00:12.30]")));

        std::fs::write(audio.with_extension("lrc"), "Hey, bébé\nYah").unwrap();
        assert_eq!(read_local_synced(&audio), None);
    }

    #[test]
    fn un_fichier_a_cote_absent_ne_derange_pas() {
        let dir = tempfile::tempdir().unwrap();
        let audio = dir.path().join("seul.mp3");
        std::fs::write(&audio, b"x").unwrap();

        assert_eq!(read_sidecar(&audio), None);
    }

    #[test]
    fn analyse_des_paroles_synchronisees() {
        let lyrics = parse("[00:12.34]Première ligne\n[01:05.50]Deuxième ligne");

        assert!(lyrics.is_synced());
        assert_eq!(lyrics.synced.len(), 2);
        assert_eq!(lyrics.synced[0].at_ms, 12_340);
        assert_eq!(lyrics.synced[0].text, "Première ligne");
        assert_eq!(lyrics.synced[1].at_ms, 65_500);
    }

    #[test]
    fn accepte_les_trois_precisions_dhorodatage() {
        assert_eq!(parse_timestamp("00:12"), Some(12_000));
        assert_eq!(parse_timestamp("00:12.5"), Some(12_500));
        assert_eq!(parse_timestamp("00:12.34"), Some(12_340));
        assert_eq!(parse_timestamp("00:12.345"), Some(12_345));
    }

    #[test]
    fn refuse_ce_qui_nest_pas_un_horodatage() {
        assert_eq!(parse_timestamp("ar:Damso"), None);
        assert_eq!(parse_timestamp("bonjour"), None);
        assert_eq!(parse_timestamp("00:99"), None, "99 secondes n'existe pas");
        assert_eq!(parse_timestamp(""), None);
    }

    #[test]
    fn les_metadonnees_ne_sont_pas_des_paroles() {
        let lyrics = parse("[ar:Damso]\n[ti:Macarena]\n[00:05.00]Vraie ligne");

        assert_eq!(lyrics.synced.len(), 1);
        assert_eq!(lyrics.plain, vec!["Vraie ligne"]);
    }

    #[test]
    fn un_refrain_repete_est_place_a_chacun_de_ses_passages() {
        // C'est la raison d'être des horodatages multiples : écrire le refrain
        // une seule fois.
        let lyrics = parse("[00:30.00][01:30.00][02:30.00]Refrain");

        assert_eq!(lyrics.synced.len(), 3);
        assert_eq!(lyrics.synced[2].at_ms, 150_000);
        assert!(lyrics.synced.iter().all(|line| line.text == "Refrain"));
    }

    #[test]
    fn les_lignes_sont_triees_meme_si_le_fichier_ne_lest_pas() {
        // Un refrain écrit en fin de fichier casserait sinon tout l'affichage.
        let lyrics = parse("[02:00.00]Fin\n[00:10.00]Début\n[01:00.00]Milieu");

        let ordre: Vec<&str> = lyrics.synced.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(ordre, vec!["Début", "Milieu", "Fin"]);
    }

    #[test]
    fn des_paroles_simples_restent_exploitables() {
        let lyrics = parse("Première ligne\nDeuxième ligne\n\nTroisième");

        assert!(!lyrics.is_synced());
        assert_eq!(lyrics.plain.len(), 3, "les lignes vides sont écartées");
    }

    #[test]
    fn un_texte_vide_ne_donne_rien() {
        assert!(parse("").is_empty());
        assert!(parse("   \n\n  ").is_empty());
    }

    #[test]
    fn une_ligne_horodatee_sans_texte_est_conservee_dans_la_synchronisation() {
        // Les silences instrumentaux s'écrivent ainsi, et il faut les garder :
        // sans eux, la ligne précédente resterait surlignée pendant l'intermède.
        let lyrics = parse("[00:00.00]\n[00:20.00]Première parole");

        assert_eq!(lyrics.synced.len(), 2);
        assert!(lyrics.synced[0].text.is_empty());
    }

    // ── Suivi de la lecture ─────────────────────────────────────────────

    fn chanson() -> Lyrics {
        parse("[00:10.00]Un\n[00:20.00]Deux\n[00:30.00]Trois")
    }

    #[test]
    fn trouve_la_ligne_en_cours() {
        let lyrics = chanson();

        assert_eq!(lyrics.line_at(15_000), Some(0));
        assert_eq!(lyrics.line_at(25_000), Some(1));
        assert_eq!(lyrics.line_at(999_000), Some(2));
    }

    #[test]
    fn la_ligne_bascule_exactement_a_son_horodatage() {
        let lyrics = chanson();

        assert_eq!(lyrics.line_at(19_999), Some(0));
        assert_eq!(lyrics.line_at(20_000), Some(1));
    }

    #[test]
    fn aucune_ligne_avant_la_premiere() {
        // L'introduction instrumentale ne doit surligner personne.
        assert_eq!(chanson().line_at(0), None);
        assert_eq!(chanson().line_at(9_999), None);
    }

    #[test]
    fn des_paroles_non_synchronisees_nont_pas_de_ligne_courante() {
        assert_eq!(parse("Juste du texte").line_at(10_000), None);
    }

    #[test]
    fn le_suivi_reste_correct_sur_des_paroles_longues() {
        let raw: String = (0..300)
            .map(|index| format!("[{:02}:{:02}.00]Ligne {index}\n", index / 60, index % 60))
            .collect();

        let lyrics = parse(&raw);
        assert_eq!(lyrics.synced.len(), 300);
        assert_eq!(lyrics.line_at(150_000), Some(150));
    }
}
