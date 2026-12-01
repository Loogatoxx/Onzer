# MASTER.md — système de design d'Onzer « Bande master »

Source unique de vérité du design. Chaque couleur, police, espacement, rayon et durée de
l'interface vient d'ici ; les jetons de code vivent dans `src/styles/globals.css` (bloc `@theme`).
Produit par le pipeline `paint` de genjutsu (mode refonte), le 1er décembre 2026.

## Thèses

**Thèse visuelle** (non validée : session autonome, sans réponse humaine) — Onzer est
l'étiquette d'une bande master d'archive pour quelqu'un qui possède ses fichiers : un châssis
bleu-noir presque neutre où la seule couleur vive vient de la pochette en cours, un ambre
d'aiguille de VU-mètre qui marque l'action **et** ce qui joue (dans un lecteur, l'action
principale et l'état qu'il existe pour montrer sont la même chose : ce qui sonne), Avenir Next
Heavy pour les titres (livrée avec macOS, aucune requête réseau, cohérent avec un lecteur 100 %
hors ligne ; sur Android, la chaîne retombe sur Roboto), et les données propres à chaque fichier
— format, fréquence, durée, lectures — écrites en chiffres mono tabulaires, comme sur la tranche
d'une boîte de bande. Densité moyenne-forte (unité 4 px), surfaces pleines et plates, filets fins,
rayons courts : 4 px pour une pochette, 8 px pour un contrôle, pastilles en 999 px.

**Premier écran** — l'en-tête de la bibliothèque : le bouton de lecture ambre et les vrais
comptes de la bibliothèque en paires étiquette mono / valeur (MORCEAUX 3 177 · ARTISTES 820 ·
ALBUMS 1 883). Sur un écran étroit, les paires passent à la ligne, chaque valeur sous son nom.

**Thèse d'interaction** (non validée) — sec : 120 à 220 ms sur `cubic-bezier(0.22, 1, 0.36, 1)` ;
au survol, le fond d'une ligne s'éclaircit en 120 ms, sans translation ni échelle ; rien ne se
révèle au défilement ; interdits : rebond, parallaxe, boucles décoratives (une boucle ne signale
qu'un travail en cours réel), verre dépoli hors modales.

**Le mouvement signature** — au changement de morceau, le fond du grand lecteur prend la teinte
dominante de la pochette en 400 ms, par transition de
`background-color` sous un dégradé fixe vers `base`. Avant le premier morceau, et pour une
pochette absente, le fond reste `surface`. En mouvement réduit, la teinte change d'un coup.

**Motifs autorisés :** étiquettes mono en capitales, limitées aux données du fichier et aux
chiffres tabulaires ; filets fins ; points médians entre métadonnées réelles ; dégradé teinté par
la pochette, sur le grand lecteur seulement ; grain de tramage sous ce dégradé (un écran n'a que
256 niveaux par canal : sans trame, le fondu sur le noir fait des marches visibles).

*Révisé après lecture du projet :* la teinte ne s'étend pas aux en-têtes d'album. `globals.css`
garde la trace d'un en-tête de bibliothèque teinté, essayé puis retiré parce que la page devait
rester une surface ; la thèse ne refait pas ce chemin.

Écartés : clone de Spotify (noir, vert, cartes arrondies) ; lecteur blanc minimal ; bac à
vinyles ; platine cassette rétro. Retenu : la boîte de bande master.

Cadrans (search.py) : variance 3 (« surfaces pleines et plates, rayons courts »), motion 2
(« sec, rien au défilement »), density 7 (« densité moyenne-forte »).
Repris de ui-ux-pro-max : la famille ambre de l'accent, les anti-motifs « mise en page
encombrée » et « mauvaise ergonomie de lecteur ». Écarté : modèle de page d'accueil, rouge sur
crème (fond papier chaud), Inter (requête réseau), typographie géante, révélations au défilement.

## Couleurs (sombre uniquement)

| Jeton | Valeur | Rôle | Contraste sur `base` |
|---|---|---|---|
| `base` | `#0B0C0E` | fond de l'application | — |
| `surface` | `#131418` | colonnes, barres | — |
| `elevated` | `#1B1D22` | survol, cartes, menus | — |
| `raised` | `#25272D` | pistes de progression, survol fort | — |
| `line` | `#24262C` | filets | — |
| `line-soft` | `#17191D` | filets discrets | — |
| `ink` | `#F2F2F0` | texte principal | 17,5:1 |
| `ink-muted` | `#A6A8AF` | texte secondaire | 8,2:1 |
| `ink-faint` | `#858891` | étiquettes, métadonnées | 5,4:1 (4,6:1 sur `elevated`) |
| `accent` | `#E89B32` | action + ce qui joue | 8,5:1 ; `base` sur accent 8,5:1 |
| `accent-soft` | `#F2B865` | survol de l'accent | — |
| `ok` | `#5BD08A` | succès | 10,1:1 |
| `warn` | `#E9D35B` | avertissement | 13,0:1 |
| `danger` | `#F07070` | erreur, destruction | 6,8:1 |
| `teinte` (dynamique) | dominante de la pochette | fond du grand lecteur | sous dégradé vers `base` |

Texte sur un aplat d'accent : toujours `text-base`, jamais blanc.

## Typographie

- `font-sans` / `font-display` : `"Avenir Next", "Avenir", -apple-system, "Helvetica Neue", Roboto, system-ui, sans-serif`.
- `font-mono` : `ui-monospace, "SF Mono", "Roboto Mono", Menlo, monospace` — données de fichier et chiffres seulement.
- Échelle : 44 / 32 / 22 / 18 / 14 (corps bureau) / 13 / 12 / 11 ; étiquette mono 10,5 px, capitales, +0,08 em.
- Poids : 800 titres d'affichage (crénage −0,035 em), 700 titres de section, 600 titres de ligne, 400 corps.
- Chiffres alignés : `tabular-nums` sur toute durée, tout compte.

## Espacement

Unité 4 px : 4, 8, 12, 16, 24, 32, 48. Marge latérale 16 px sur téléphone, 24 px sur bureau.
Ligne de morceau : 56 px de haut sur téléphone (pochette 44 px), 48 px sur bureau.

## Rayons

`radius-cover` 4 px (pochettes), `radius-control` 8 px (boutons carrés, lignes, menus, cartes),
999 px (pastilles, boutons ronds).

## Ombres

Aucune sur les surfaces. Seuls les menus flottants et les modales portent une ombre
(`shadow-2xl shadow-black/60`), parce qu'ils passent réellement au-dessus du contenu.

## Composants de base

- **Bouton principal** : aplat `accent`, texte `base`, pastille ; survol `accent-soft` 120 ms ;
  focus anneau `accent` 2 px décalé de 2 px ; désactivé à 40 % d'opacité.
- **Bouton secondaire** : aplat `elevated`, texte `ink` ; survol `raised`.
- **Bouton de lecture** : disque `accent`, icône `base`.
- **Ligne de morceau** : fond transparent, survol `elevated` 120 ms ; morceau en cours : titre `accent`.
- **Étiquette de fichier** : classe `etiquette` (mono, capitales, `ink-faint`).
- **Pastille de filtre** : `elevated` au repos, `ink` sur fond / texte `base` quand active.

## Mouvement

| Jeton | Valeur | Usage |
|---|---|---|
| `ease-out-soft` | `cubic-bezier(0.22, 1, 0.36, 1)` | toute transition |
| `duration-rapide` | 120 ms | survol, appui |
| `duration-base` | 180 ms | ouverture de menu, changement d'état |
| `duration-teinte` | 400 ms | le mouvement signature |

Mouvement réduit : toutes les durées tombent à 0,01 ms (`globals.css`).
