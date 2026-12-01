import { Artwork } from "@/features/library/Artwork";
import { useSwipeGesture } from "./useSeekGesture";
import { Icon } from "@/components/Icon";
import type { PlaybackSnapshot } from "@/lib/ipc";

/**
 * Le lecteur, réduit à ce qui tient au-dessus des onglets.
 *
 * # Ce qu'on garde, et pourquoi si peu
 *
 * La barre du bureau porte dix commandes : lecture, précédent, suivant,
 * position, volume, aléatoire, répétition, favori, paroles, file. Sur un
 * téléphone, elles deviendraient dix cibles de six millimètres côte à côte.
 *
 * Il reste donc **la pochette, le titre, le cœur et lecture** — la même
 * barre que Spotify, que la main connaît déjà. Le morceau suivant n'a plus de
 * bouton : on pousse la barre vers la gauche, comme on tourne une page, et
 * vers la droite pour revenir. Le reste se trouve dans l'écran de lecture,
 * qu'on ouvre en touchant la barre.
 *
 * # Pourquoi le cœur ici
 *
 * « J'aime ce morceau » se décide pendant qu'il passe, souvent sans regarder
 * l'écran. L'obliger à ouvrir le grand lecteur, c'est perdre la moitié de
 * ces envies en chemin.
 *
 * # La ligne de progression
 *
 * Deux pixels, sans poignée. Elle n'est pas là pour qu'on s'en serve mais pour
 * qu'on sache où l'on en est — se déplacer dans le morceau demande de la
 * précision, donc un grand écran.
 */
export function MiniPlayer({
  state,
  onToggle,
  onNext,
  onPrevious,
  isLoved,
  onToggleLoved,
  onOpen,
  onOpenQueue,
}: {
  state: PlaybackSnapshot;
  onToggle: () => void;
  onNext: () => void;
  onPrevious: () => void;
  isLoved: boolean;
  onToggleLoved: () => void;
  /** Ouvre l'écran de lecture, où tout le reste se trouve. */
  onOpen: () => void;
  /**
   * Ouvre la file d'attente.
   *
   * # Pourquoi ici plutôt que dans le grand lecteur
   *
   * « Qu'est-ce qui vient après ? » est une question qu'on se pose en
   * écoutant, pas en contemplant une pochette. Elle mérite d'être à un appui,
   * depuis la barre qui ne quitte jamais l'écran.
   */
  onOpenQueue: () => void;
}) {
  const geste = useSwipeGesture((sens) => (sens < 0 ? onNext() : onPrevious()));
  const track = state.current;
  if (track === null) return null;

  const ratio =
    state.durationMs > 0 ? Math.min(1, state.positionMs / state.durationMs) : 0;

  return (
    // Un glissement horizontal change de morceau : vers la gauche le
    // suivant, vers la droite le précédent — le geste de Spotify.
    <div className="shrink-0 touch-pan-y border-t border-line bg-elevated" {...geste}>
      {/* # Deux cent cinquante millisecondes, et en ligne droite

          Le cœur pousse la position toutes les 250 ms. La barre s'animait sur
          500 : elle mettait deux tics à rejoindre une valeur qui en avait déjà
          changé, et ne rattrapait donc jamais rien — elle flottait.

          En ligne droite, aussi : une barre de lecture avance à vitesse
          constante. Lui donner une courbe de décélération la fait bondir puis
          ramper à chaque tic, ce qui est exactement le contraire de ce qu'elle
          raconte. Et c'est une mise à l'échelle, pas une largeur : la largeur
          se recalcule, l'échelle se compose. */}
      <div className="h-[2px] bg-raised">
        <div
          className="h-full origin-left bg-accent transition-transform duration-[250ms] ease-linear"
          style={{ transform: `scaleX(${ratio})` }}
        />
      </div>

      <div className="flex items-center gap-3 px-3 py-2">
        <button
          type="button"
          onClick={onOpen}
          className="pression flex min-w-0 flex-1 items-center gap-3 text-left"
        >
          <Artwork hash={track.artworkHash} className="h-11 w-11 shrink-0 rounded-md" />

          <span className="min-w-0 flex-1">
            <span className="block truncate text-[13px] font-medium text-ink">
              {track.title}
            </span>
            <span className="block truncate text-[11px] text-ink-muted">
              {track.artist ?? "Artiste inconnu"}
            </span>
          </span>
        </button>

        <button
          type="button"
          aria-label={isLoved ? "Retirer des favoris" : "Ajouter aux favoris"}
          aria-pressed={isLoved}
          onClick={onToggleLoved}
          className={`pression flex h-12 w-12 shrink-0 items-center justify-center ${
            isLoved ? "text-accent" : "text-ink-muted"
          }`}
        >
          <Icon name={isLoved ? "heartFilled" : "heart"} size={20} />
        </button>

        <button
          type="button"
          aria-label={state.isPlaying ? "Pause" : "Lire"}
          onClick={onToggle}
          className="pression flex h-12 w-12 shrink-0 items-center justify-center text-ink"
        >
          <Icon name={state.isPlaying ? "pause" : "play"} size={22} />
        </button>

        <button
          type="button"
          aria-label="File d'attente"
          onClick={onOpenQueue}
          className="pression flex h-12 w-12 shrink-0 items-center justify-center text-ink-muted"
        >
          <Icon name="queue" size={19} />
        </button>
      </div>
    </div>
  );
}
