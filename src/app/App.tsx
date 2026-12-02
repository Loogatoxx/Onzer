import { useCallback, useEffect, useRef, useState } from "react";

import { AppShell } from "@/app/AppShell";
import { SetupView } from "@/features/library/SetupView";
import { ipc, type AppStatus } from "@/lib/ipc";

/**
 * Racine de l'application.
 *
 * Aiguille sur trois états, volontairement distincts (ADR-006) :
 *
 * * pas de racine configurée  → écran de configuration ;
 * * racine configurée mais volume absent → bandeau d'avertissement, la
 *   bibliothèque reste consultable ;
 * * tout va bien → la bibliothèque.
 */
export function App() {
  const [status, setStatus] = useState<AppStatus | null>(null);
  const [error, setError] = useState<string | null>(null);

  // # Pourquoi un délai et une nouvelle tentative
  //
  // `appStatus` n'était demandé qu'une fois. Si sa réponse ne revenait jamais
  // (revenir sur l'app après un long moment en arrière-plan), l'écran restait
  // sur « Ouverture de la base… » sans rien proposer : il fallait fermer
  // l'application de force. Maintenant, sans réponse au bout de quelques
  // secondes, on redemande, et l'on propose un bouton tant que rien ne vient.
  const [lent, setLent] = useState(false);

  const attente = useRef(false);

  const refresh = useCallback(() => {
    setLent(false);
    attente.current = true;
    const minuteur = window.setTimeout(() => {
      // Toujours pas de réponse : on le dit, et on redemande.
      if (!attente.current) return;
      setLent(true);
      window.setTimeout(() => {
        if (attente.current) refresh();
      }, 6000);
    }, 6000);
    ipc
      .appStatus()
      .then((value) => {
        attente.current = false;
        setStatus(value);
      })
      .catch((cause: unknown) => {
        attente.current = false;
        setError(String(cause));
      })
      .finally(() => window.clearTimeout(minuteur));
  }, []);

  useEffect(refresh, [refresh]);

  // Revenir sur l'app (écran rallumé, fenêtre de nouveau visible) : si l'on
  // n'a toujours pas de réponse, on redemande tout de suite.
  useEffect(() => {
    const quandVisible = () => {
      if (document.visibilityState === "visible" && status === null && error === null) {
        refresh();
      }
    };
    document.addEventListener("visibilitychange", quandVisible);
    return () => document.removeEventListener("visibilitychange", quandVisible);
  }, [refresh, status, error]);

  if (error !== null) {
    return (
      <Centered>
        <BackendError message={error} />
      </Centered>
    );
  }

  if (status === null) {
    return (
      <Centered>
        <div className="flex flex-col items-center gap-4">
          <p className="text-sm text-ink-muted">Ouverture de la base…</p>
          {lent && (
            <>
              <p className="max-w-xs text-center text-xs text-ink-faint">
                Ça prend plus de temps que prévu. Onzer réessaie toutes les six secondes ;
                tu peux aussi réessayer maintenant.
              </p>
              <button
                type="button"
                onClick={refresh}
                className="rounded-full bg-accent px-5 py-2 text-[13px] font-semibold text-base transition-colors hover:bg-accent-soft"
              >
                Réessayer
              </button>
            </>
          )}
        </div>
      </Centered>
    );
  }

  if (status.libraryRoot === null) {
    return (
      <Centered>
        <Branding />
        <div className="mt-10">
          <SetupView onReady={refresh} />
        </div>
      </Centered>
    );
  }

  return (
    <div className="flex h-full flex-col bg-base">
      {!status.libraryOnline && <OfflineBanner root={status.libraryRoot} />}
      <div className="min-h-0 flex-1">
        {/* Changer de dossier change de bibliothèque : c'est l'état de
            l'application entier qu'il faut relire, pas seulement la liste
            affichée. */}
        <AppShell libraryRoot={status.libraryRoot} onRacineChangee={refresh} />
      </div>
    </div>
  );
}

function Centered({ children }: { children: React.ReactNode }) {
  return (
    <div className="relative flex h-full flex-col bg-base">
      <AmbientGlow />
      <div className="drag-region h-9 shrink-0" />
      <main className="relative flex flex-1 items-center justify-center px-8 pb-12">
        <div className="w-full max-w-lg">{children}</div>
      </main>
    </div>
  );
}

/** Géométrie du halo, partagée par le dégradé et par sa trame. */
const HALO = "60rem 32rem at 50% -12rem";

/**
 * Halo d'ambiance de l'écran d'accueil.
 *
 * Un dégradé radial, et non un cercle flouté : un disque en `blur` garde un
 * bord — très doux, mais présent — que l'œil finit toujours par repérer sur un
 * fond aussi sombre. Le dégradé, lui, s'éteint mathématiquement à zéro.
 *
 * # Mais zéro en mathématiques n'est pas zéro à l'écran
 *
 * Dix pour cent de violet sur du #08080a, cela fait six niveaux de luminance
 * répartis sur cinq cents pixels de rayon. Un écran n'en a pas d'autres à
 * offrir : il dessine donc six anneaux concentriques là où l'on croyait poser
 * un souffle. Le grain remplit ces anneaux — c'est la seule issue, et c'est
 * celle qu'emploie tout ce qui affiche des noirs pour de bon.
 */
function AmbientGlow() {
  return (
    <div
      aria-hidden
      className="grain pointer-events-none absolute inset-0"
      style={
        {
          backgroundImage: `radial-gradient(${HALO}, color-mix(in srgb, var(--color-accent) 10%, transparent), transparent 70%)`,
          // La trame épouse la forme du halo : elle s'éteint là où il s'éteint,
          // faute de quoi on verrait la frontière du grain à la place des
          // anneaux qu'il efface.
          "--grain-masque": `radial-gradient(${HALO}, #000, transparent 70%)`,
        } as React.CSSProperties
      }
    />
  );
}

function Branding() {
  return (
    <div className="text-center">
      <div className="mx-auto flex h-16 w-16 items-center justify-center rounded-2xl bg-accent">
        <svg viewBox="0 0 24 24" className="h-8 w-8 text-base" aria-hidden>
          <path fill="currentColor" d="M12 3v10.55A4 4 0 1 0 14 17V7h4V3h-6Z" />
        </svg>
      </div>
      <h1 className="mt-5 text-3xl font-semibold tracking-tight text-ink">Onzer</h1>
      <p className="mt-1.5 text-sm text-ink-muted">Ta musique. Ton disque. Aucun cloud.</p>
    </div>
  );
}

/**
 * Le volume est débranché. Rien n'est perdu : la bibliothèque, les playlists
 * et les statistiques restent consultables, seuls les fichiers sont absents.
 */
function OfflineBanner({ root }: { root: string }) {
  return (
    <div className="shrink-0 border-b border-warn/25 bg-warn/5 px-5 py-2.5">
      <p className="text-xs text-warn">
        Bibliothèque hors ligne — le volume contenant{" "}
        <span className="font-mono">{root}</span> n'est pas monté. Tes morceaux
        sont toujours là, seuls les fichiers sont inaccessibles.
      </p>
    </div>
  );
}

function BackendError({ message }: { message: string }) {
  return (
    <div className="rounded-xl border border-danger/25 bg-danger/5 p-4">
      <p className="text-sm font-medium text-danger">Backend injoignable</p>
      <p className="mt-1.5 text-xs leading-relaxed text-ink-muted">{message}</p>
      <p className="mt-3 text-xs text-ink-faint">
        Attendu si la page est ouverte dans un navigateur : Onzer doit être
        lancé via <code className="text-ink-muted">npm run app</code>.
      </p>
    </div>
  );
}
