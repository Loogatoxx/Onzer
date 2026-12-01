import { useEffect, useState } from "react";

import { Icon } from "@/components/Icon";
import { ipc, type DriveReport, type DriveStatus } from "@/lib/ipc";

/**
 * La synchronisation par Google Drive — facultative, éteinte par défaut.
 *
 * # Pourquoi une carte à part, sous les deux autres
 *
 * La synchronisation par Wi-Fi reste le chemin principal : rien ne sort de la
 * maison. Drive est une extension qu'on choisit, pour synchroniser de
 * n'importe où, même quand l'autre appareil est éteint. La poser **en dessous**
 * dit cette hiérarchie sans avoir à l'écrire.
 *
 * # Pourquoi le bouton de connexion parle d'attente
 *
 * La connexion se termine dans le navigateur, pas ici. Sans un mot, le bouton
 * paraîtrait mort pendant que l'utilisateur lit l'écran de consentement de
 * Google — et il cliquerait une deuxième fois.
 */
export function CarteDrive({ onSynced }: { onSynced: () => void }) {
  const [statut, setStatut] = useState<DriveStatus | null>(null);
  const [attente, setAttente] = useState<"connexion" | "synchro" | "deconnexion" | null>(null);
  const [erreur, setErreur] = useState<string | null>(null);
  const [rapport, setRapport] = useState<DriveReport | null>(null);

  useEffect(() => {
    void ipc
      .driveStatus()
      .then(setStatut)
      .catch(() => setStatut(null));
  }, []);

  async function agir(
    nature: "connexion" | "synchro" | "deconnexion",
    action: () => Promise<void>,
  ) {
    setAttente(nature);
    setErreur(null);
    try {
      await action();
    } catch (cause) {
      setErreur(String(cause));
    } finally {
      setAttente(null);
    }
  }

  // Pas encore lu : rien plutôt qu'un état faux qui clignoterait.
  if (statut === null) return null;

  if (!statut.disponible) {
    return (
      <p className="mt-3 max-w-4xl rounded-xl bg-surface px-5 py-4 text-[12px] leading-relaxed text-ink-faint">
        La synchronisation par Google Drive n&apos;est pas encore disponible sur
        cet appareil.
      </p>
    );
  }

  return (
    <section className="mt-3 max-w-4xl rounded-xl bg-surface p-5">
      <div className="flex items-start justify-between gap-4">
        <div>
          <h2 className="text-sm font-semibold text-ink">Google Drive</h2>
          <p className="mt-1 max-w-xl text-[13px] leading-relaxed text-ink-muted">
            Facultatif. Synchronise depuis n&apos;importe où, même quand
            l&apos;autre appareil est éteint : chacun dépose son état dans un
            dossier « Onzer » de ton Drive, et l&apos;autre le relève. Onzer ne
            voit que ce dossier — rien d&apos;autre de ton Drive.
          </p>
        </div>
        <span className="mt-0.5 shrink-0 text-ink-faint">
          <Icon name="devices" size={18} />
        </span>
      </div>

      {statut.connecte ? (
        <div className="mt-4">
          <p className="text-[12px] text-ink-faint">
            Connecté{statut.compte !== null ? ` : ${statut.compte}` : ""}
          </p>

          <div className="mt-3 flex flex-wrap items-center gap-3">
            <button
              type="button"
              disabled={attente !== null}
              onClick={() =>
                void agir("synchro", async () => {
                  setRapport(null);
                  const obtenu = await ipc.driveSync();
                  setRapport(obtenu);
                  onSynced();
                })
              }
              className="rounded-xl bouton-accent px-4 py-2.5 text-sm font-medium disabled:opacity-50"
            >
              {attente === "synchro" ? "Synchronisation…" : "Synchroniser par Drive"}
            </button>

            <button
              type="button"
              disabled={attente !== null}
              onClick={() =>
                void agir("deconnexion", async () => {
                  setRapport(null);
                  setStatut(await ipc.driveDisconnect());
                })
              }
              className="pression rounded-lg px-3 py-2 text-[13px] text-ink-muted hover:text-ink disabled:opacity-50"
            >
              {attente === "deconnexion" ? "Déconnexion…" : "Se déconnecter"}
            </button>
          </div>
        </div>
      ) : (
        <div className="mt-4">
          <button
            type="button"
            disabled={attente !== null}
            onClick={() => void agir("connexion", async () => setStatut(await ipc.driveConnect()))}
            className="rounded-xl border border-line px-4 py-2.5 text-sm font-medium text-ink hover:bg-raised disabled:opacity-60"
          >
            {attente === "connexion" ? "En attente de Google…" : "Se connecter avec Google"}
          </button>
          {attente === "connexion" && (
            <p className="mt-2 text-[12px] leading-relaxed text-ink-faint">
              Termine dans ton navigateur : choisis ton compte et accepte. Onzer
              reprend la main tout seul.
            </p>
          )}
        </div>
      )}

      {rapport !== null && <RapportDrive rapport={rapport} />}

      {erreur !== null && (
        <p className="mt-4 rounded-lg border border-danger/25 bg-danger/5 px-3 py-2.5 text-[12px] leading-relaxed text-danger">
          {erreur}
        </p>
      )}
    </section>
  );
}

/**
 * Ce que la synchronisation a relevé.
 *
 * # Pourquoi « personne d'autre » n'est pas une erreur
 *
 * Au premier passage, le Drive ne contient que notre propre état : il n'y a
 * rien à relever, et c'est normal. Le dire évite de croire à une panne.
 */
function RapportDrive({ rapport }: { rapport: DriveReport }) {
  if (rapport.appareils.length === 0) {
    return (
      <p className="mt-4 rounded-lg border border-accent/25 bg-accent/5 px-3.5 py-3 text-[13px] leading-relaxed text-ink">
        Ton état est déposé sur Drive. Aucun autre appareil n&apos;y a encore
        déposé le sien : synchronise depuis l&apos;autre appareil pour qu&apos;ils
        se retrouvent.
      </p>
    );
  }

  return (
    <div className="mt-4 space-y-2">
      {rapport.appareils.map((appareil) => {
        const recus = appareil.favoris + appareil.paroles + appareil.playlists;
        return (
          <div
            key={appareil.appareil}
            className="rounded-lg border border-accent/25 bg-accent/5 px-3.5 py-3 text-[13px] leading-relaxed text-ink"
          >
            <p className="font-medium">
              {recus === 0 ? `Déjà d'accord avec ${appareil.appareil}` : `Repris de ${appareil.appareil}`}
            </p>
            {recus > 0 && (
              <ul className="mt-1.5 space-y-0.5 text-ink-muted">
                {appareil.favoris > 0 && (
                  <li>
                    {appareil.favoris} favori{appareil.favoris > 1 ? "s" : ""}
                  </li>
                )}
                {appareil.paroles > 0 && (
                  <li>
                    {appareil.paroles} morceau{appareil.paroles > 1 ? "x" : ""} avec des paroles
                  </li>
                )}
                {appareil.playlists > 0 && (
                  <li>
                    {appareil.playlists} playlist{appareil.playlists > 1 ? "s" : ""}
                  </li>
                )}
              </ul>
            )}
            {appareil.manquants.length > 0 && (
              <p className="mt-2 text-[12px] text-ink-faint">
                {appareil.manquants.length} morceau{appareil.manquants.length > 1 ? "x" : ""} de{" "}
                {appareil.appareil} {appareil.manquants.length > 1 ? "manquent" : "manque"} ici. Le
                transfert des fichiers par Drive arrive à l&apos;étape suivante.
              </p>
            )}
          </div>
        );
      })}
    </div>
  );
}
