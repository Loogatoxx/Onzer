import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";

import { Icon } from "@/components/Icon";
import { DiscoverPanel } from "@/features/home/DiscoverPanel";
import { formatDuration, ipc, type PlaylistComparison } from "@/lib/ipc";

/**
 * Ce qui manque à la bibliothèque.
 *
 * # Deux façons de répondre à la même question
 *
 * | Point de départ | Ce qu'on obtient |
 * |---|---|
 * | Une playlist qu'on possède ailleurs | Les titres qu'on n'a pas |
 * | Ses propres goûts | Des titres et des artistes qu'on ne connaît pas encore |
 *
 * La seconde est placée en premier : elle fonctionne d'un seul clic, sans rien
 * installer ni configurer.
 *
 * # Ce qu'Onzer ne fait pas
 *
 * Il ne télécharge rien, n'embarque aucun téléchargeur, et n'exécute aucune
 * commande. Les formules proposées assemblent ce qu'on taperait autrement à la
 * main, pour l'outil qu'on utilise déjà.
 */
export function SyncView() {
  return (
    <div className="px-6 pb-16 pt-8 sm:px-10">
      <header className="mx-auto max-w-3xl">
        <p className="text-xs font-semibold uppercase tracking-[0.16em] text-ink-faint">
          Compléter la bibliothèque
        </p>
        <h1 className="display-xl mt-2 text-[clamp(1.75rem,4vw,2.75rem)] text-ink">
          Ce qui te manque
        </h1>
      </header>

      <div className="mx-auto mt-8 max-w-3xl">
        <section>
          <h2 className="display text-[clamp(1.15rem,2.4vw,1.6rem)] text-ink">
            D'après tes goûts
          </h2>
          <p className="mt-1 max-w-xl text-[13px] leading-relaxed text-ink-muted">
            Des titres et des artistes que tu n'as pas, déduits de ce que tu
            écoutes déjà.
          </p>

          <div className="mt-5">
            <DiscoverPanel />
          </div>
        </section>

        <div className="my-12 border-t border-line" />

        <FromPlaylist />
      </div>
    </div>
  );
}

/**
 * Comparaison à une playlist Spotify.
 *
 * # Pourquoi ça passe par un fichier
 *
 * Le premier jet interrogeait l'API Spotify avec des identifiants créés par
 * l'utilisateur. Spotify a répondu **403 — « Active premium subscription
 * required for the owner of the app »** : lire une playlist publique exige
 * maintenant un abonnement payant sur le compte propriétaire de l'application.
 *
 * `spotdl`, déjà installé, sait produire la liste sans rien télécharger et sans
 * aucun identifiant. Le partage des rôles ne change pas : son outil va chercher
 * la liste, Onzer la compare.
 */
function FromPlaylist() {
  const [url, setUrl] = useState("");
  const [saveCommand, setSaveCommand] = useState("");
  const [comparison, setComparison] = useState<PlaylistComparison | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  const [pasted, setPasted] = useState("");

  function copy(text: string, key: string) {
    void navigator.clipboard.writeText(text);
    setCopied(key);
    setTimeout(() => setCopied(null), 2000);
  }

  async function prepare() {
    setError(null);
    try {
      setSaveCommand(await ipc.playlistSaveCommand(url));
    } catch (cause) {
      setError(String(cause));
    }
  }

  async function comparePasted() {
    setLoading(true);
    setError(null);

    try {
      setComparison(await ipc.comparePlaylistText(pasted));
    } catch (cause) {
      setError(String(cause));
    } finally {
      setLoading(false);
    }
  }

  async function pick() {
    const selected = await open({
      multiple: false,
      title: "Choisir une liste de titres",
      filters: [
        { name: "Listes de titres", extensions: ["csv", "txt", "spotdl", "json"] },
      ],
    });
    if (typeof selected !== "string") return;

    setLoading(true);
    setError(null);

    try {
      setComparison(await ipc.comparePlaylistFile(selected));
    } catch (cause) {
      setError(String(cause));
    } finally {
      setLoading(false);
    }
  }

  return (
    <section>
      <h2 className="display text-[clamp(1.15rem,2.4vw,1.6rem)] text-ink">
        Depuis une liste que tu possèdes
      </h2>
      <p className="mt-1 max-w-2xl text-[13px] leading-relaxed text-ink-muted">
        Colle n&apos;importe quelle liste de titres — Onzer reconnaît le format
        tout seul. La comparaison ne dépend d&apos;aucun service.
      </p>

      <div className="mt-5 rounded-xl bg-surface p-4">
        <p className="text-[13px] font-semibold text-ink">Coller une liste</p>
        <p className="mt-1 text-[12px] leading-relaxed text-ink-faint">
          Un CSV exporté (Exportify et compagnie), ou une ligne par morceau au
          format <span className="font-mono">Artiste - Titre</span>.
        </p>

        <textarea
          value={pasted}
          spellCheck={false}
          onChange={(event) => setPasted(event.target.value)}
          placeholder={"Damso - Macarena\nNépal - Radeau\nLuidji - Bandana"}
          className="mt-3 h-40 w-full resize-none rounded-lg bg-base p-3 font-mono text-[12px] leading-relaxed text-ink placeholder:text-ink-faint focus:outline focus:outline-1 focus:outline-accent"
        />

        <div className="mt-3 flex flex-wrap gap-3">
          <button
            type="button"
            disabled={loading || pasted.trim() === ""}
            onClick={() => void comparePasted()}
            className="flex items-center gap-2 rounded-full bg-accent px-5 py-2 text-[13px] font-semibold text-base transition-opacity hover:bg-accent-soft disabled:opacity-40"
          >
            <span className={loading ? "animate-spin" : ""}>
              <Icon name={loading ? "repeat" : "search"} size={15} />
            </span>
            Comparer cette liste
          </button>

          {/* Un fichier évite le copier-coller d'un export de plusieurs
              centaines de lignes, que certains champs de saisie tronquent. */}
          <button
            type="button"
            disabled={loading}
            onClick={() => void pick()}
            className="flex items-center gap-2 rounded-full bg-elevated px-5 py-2 text-[13px] font-semibold text-ink transition-colors hover:bg-raised disabled:opacity-40"
          >
            <Icon name="folder" size={15} />
            Déposer un CSV
          </button>
        </div>
      </div>

      <details className="mt-6 rounded-xl bg-surface/60 p-4">
        <summary className="cursor-pointer text-[13px] font-semibold text-ink-muted transition-colors hover:text-ink">
          Passer par spotdl — plus automatique, mais capricieux
        </summary>

        <p className="mt-3 max-w-2xl text-[12px] leading-relaxed text-ink-faint">
          <span className="font-mono">spotdl save</span> récupère la liste tout
          seul depuis un lien. Mais Spotify a fermé son API aux applications sans
          abonnement payant — tes identifiants n&apos;y changent rien, c&apos;est
          mesuré — et le contournement anonyme de spotdl s&apos;appuie sur un
          analyseur des pages de Spotify qui tombe régulièrement en panne
          (<span className="font-mono">Could not get general hashes</span>).
          Quand il marche, c&apos;est le plus confortable ; sinon, la zone de
          collage ci-dessus, elle, marche toujours.
        </p>

      {/* ── 1. Produire la liste ─────────────────────────────────────── */}
      <div className="mt-4 flex flex-wrap gap-3">
        <input
          type="text"
          value={url}
          spellCheck={false}
          onChange={(event) => setUrl(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") void prepare();
          }}
          placeholder="https://open.spotify.com/playlist/…"
          className="h-11 min-w-0 flex-1 rounded-full bg-elevated px-5 text-sm text-ink placeholder:text-ink-faint focus:outline focus:outline-1 focus:outline-ink-faint"
        />

        <button
          type="button"
          disabled={url.trim() === ""}
          onClick={() => void prepare()}
          className="rounded-full bg-elevated px-5 text-[13px] font-semibold text-ink transition-colors hover:bg-raised disabled:opacity-40"
        >
          Préparer la commande
        </button>
      </div>

      {saveCommand !== "" && (
        <div className="mt-4 rounded-xl bg-surface p-4">
          <div className="flex flex-wrap items-baseline justify-between gap-2">
            <p className="text-[13px] font-semibold text-ink">
              1. Lance ça dans un terminal
            </p>
            <button
              type="button"
              onClick={() => copy(saveCommand, "save")}
              className="rounded-full bg-elevated px-3 py-1 text-[11px] font-semibold text-ink-muted transition-colors hover:text-ink"
            >
              {copied === "save" ? "Copié" : "Copier"}
            </button>
          </div>

          <pre className="mt-3 overflow-x-auto rounded-lg bg-base p-3 font-mono text-[11px] leading-relaxed text-ink-muted">
            {saveCommand}
          </pre>

          <p className="mt-3 text-[11px] leading-relaxed text-ink-faint">
            <span className="font-mono">save</span> ne télécharge aucun audio :
            elle ne fait que rassembler les métadonnées. Sur une grande playlist,
            comptez plusieurs minutes.
          </p>


        </div>
      )}

      {/* ── 2. Comparer ──────────────────────────────────────────────── */}
      <div className="mt-4 flex flex-wrap items-center gap-3">
        <button
          type="button"
          disabled={loading}
          onClick={() => void pick()}
          className="flex items-center gap-2 rounded-full bg-accent px-5 py-2.5 text-[13px] font-semibold text-base transition-opacity hover:bg-accent-soft disabled:opacity-40"
        >
          <span className={loading ? "animate-spin" : ""}>
            <Icon name={loading ? "repeat" : "folder"} size={15} />
          </span>
          {loading ? "Comparaison…" : "2. Choisir le fichier obtenu"}
          </button>
        </div>
      </details>

      {error !== null && (
        <p className="mt-4 rounded-lg bg-danger/10 px-4 py-3 text-[13px] leading-relaxed text-danger">
          {error}
        </p>
      )}

      {comparison !== null && (
        <div className="mt-8">
          <h3 className="display text-[clamp(1.05rem,2vw,1.35rem)] text-ink">
            {comparison.playlistName}
          </h3>
          <p className="numerals mt-1 text-[13px] text-ink-muted">
            {comparison.present} / {comparison.total} déjà dans ta bibliothèque
            {comparison.missing.length > 0 && (
              <>
                <span className="mx-1.5 text-ink-faint">·</span>
                <span className="text-warn">
                  {comparison.missing.length} manquant
                  {comparison.missing.length > 1 ? "s" : ""}
                </span>
              </>
            )}
          </p>

          {comparison.missing.length === 0 ? (
            <p className="mt-5 text-[15px] text-ok">
              Tu as déjà tout. Rien à récupérer.
            </p>
          ) : (
            <>
              {comparison.ytdlpCommand !== "" && (
                <CommandBox
                  title="Récupérer les manquants"
                  command={comparison.ytdlpCommand}
                  copied={copied === "ytdlp"}
                  onCopy={() => copy(comparison.ytdlpCommand, "ytdlp")}
                  note="yt-dlp aspire le son brut : il ne dépend d'aucun accès à Spotify. Les fichiers sont nommés « Artiste - Titre.mp3 » et déposés dans ton dossier de dépôt — Onzer les identifie et les range ensuite tout seul, avec sa propre empreinte acoustique."
                />
              )}

              {comparison.command !== "" && (
                <CommandBox
                  title="Variante spotdl"
                  command={comparison.command}
                  copied={copied === "download"}
                  onCopy={() => copy(comparison.command, "download")}
                  note="Plus confortable quand l'accès Spotify de spotdl fonctionne — il tague lui-même. À utiliser si la boucle yt-dlp ne te convient pas."
                  quiet
                />
              )}

              <ul className="mt-6 divide-y divide-line">
                {comparison.missing.map((track, index) => (
                  <li key={`${track.query}-${index}`} className="flex items-center gap-4 py-3">
                    <span className="numerals w-8 shrink-0 text-right text-[13px] text-ink-faint">
                      {index + 1}
                    </span>

                    <span className="min-w-0 flex-1">
                      <span className="block truncate text-[15px] font-medium text-ink">
                        {track.title}
                      </span>
                      <span className="block truncate text-[13px] text-ink-muted">
                        {track.artists.join(", ") || "Artiste inconnu"}
                        {track.album != null && (
                          <>
                            <span className="mx-1.5 text-ink-faint">·</span>
                            {track.album}
                          </>
                        )}
                      </span>
                    </span>

                    {track.durationMs > 0 && (
                      <span className="numerals shrink-0 text-[13px] text-ink-faint">
                        {formatDuration(track.durationMs)}
                      </span>
                    )}
                  </li>
                ))}
              </ul>
            </>
          )}
        </div>
      )}
    </section>
  );
}

/**
 * Encart d'une commande à copier.
 *
 * `quiet` distingue la variante de repli de la voie principale : deux blocs de
 * même poids visuel laisseraient croire qu'il faut lancer les deux.
 */
export function CommandBox({
  title,
  command,
  note,
  copied,
  onCopy,
  quiet = false,
}: {
  title: string;
  command: string;
  note: string;
  copied: boolean;
  onCopy: () => void;
  quiet?: boolean;
}) {
  return (
    <div className={`mt-5 rounded-xl p-4 ${quiet ? "bg-surface/50" : "bg-surface"}`}>
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <p className={`text-[13px] font-semibold ${quiet ? "text-ink-muted" : "text-ink"}`}>
          {title}
        </p>
        <button
          type="button"
          onClick={onCopy}
          className="rounded-full bg-elevated px-3 py-1 text-[11px] font-semibold text-ink-muted transition-colors hover:text-ink"
        >
          {copied ? "Copié" : "Copier"}
        </button>
      </div>

      <pre className="mt-3 max-h-32 overflow-auto rounded-lg bg-base p-3 font-mono text-[11px] leading-relaxed text-ink-muted">
        {command}
      </pre>

      <p className="mt-3 text-[11px] leading-relaxed text-ink-faint">{note}</p>
    </div>
  );
}
