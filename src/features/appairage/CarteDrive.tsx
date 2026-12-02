import { useEffect, useState } from "react";

import { Icon } from "@/components/Icon";
import {
  ipc,
  type DriveFilesReport,
  type DriveReport,
  type DriveStatus,
  type TransferProgress,
} from "@/lib/ipc";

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
 * La connexion se termine ailleurs — dans le navigateur sur le Mac, dans la
 * fenêtre native de Google sur le téléphone. Sans un mot, le bouton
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
              Termine dans la fenêtre de Google : choisis ton compte et accepte.
              Onzer reprend la main tout seul.
            </p>
          )}
        </div>
      )}

      {rapport !== null && <RapportDrive rapport={rapport} />}

      {statut.connecte && <Morceaux onSynced={onSynced} occupe={attente !== null} />}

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
  return (
    <>
      <RapportEtat rapport={rapport} />
      <RapportFichiersSynchro rapport={rapport} />
    </>
  );
}

/**
 * Les fichiers passés pendant la synchronisation.
 *
 * # Pourquoi « pas encore déposé » n'est pas une erreur
 *
 * Drive est une boîte aux lettres : un morceau n'y est que si l'appareil qui
 * l'a est passé le déposer. Le dire, avec le geste qui règle la chose, évite
 * de croire que la synchronisation a échoué.
 */
function RapportFichiersSynchro({ rapport }: { rapport: DriveReport }) {
  const lignes: string[] = [];
  if (rapport.recus > 0)
    lignes.push(`${pluriel(rapport.recus, "morceau récupéré", "morceaux récupérés")} et rangé${rapport.recus > 1 ? "s" : ""} ici`);
  if (rapport.envoyes > 0)
    lignes.push(`${pluriel(rapport.envoyes, "morceau déposé", "morceaux déposés")} pour l'autre appareil`);
  if (rapport.absents > 0)
    lignes.push(
      `${pluriel(rapport.absents, "morceau manque", "morceaux manquent")} encore : l'autre appareil ne les a pas déposés. Synchronise depuis lui, puis reviens synchroniser ici.`,
    );

  // # Le dire quand tout est bon
  //
  // Sans rien à transférer, le bloc disparaissait : on ne savait pas si la
  // synchronisation avait fini, échoué ou rien vérifié. Une phrase le dit.
  if (lignes.length === 0 && rapport.problemeFichiers === null) {
    return (
      <p className="mt-2 flex items-center gap-2 rounded-lg border border-line px-3.5 py-3 text-[12px] text-ok">
        <Icon name="check" size={14} />
        Tout est à jour : rien à déposer, rien à récupérer.
      </p>
    );
  }

  return (
    <div className="mt-2 rounded-lg border border-line px-3.5 py-3 text-[12px] leading-relaxed text-ink-muted">
      <ul className="space-y-0.5">
        {lignes.map((ligne) => (
          <li key={ligne}>{ligne}</li>
        ))}
      </ul>
      {rapport.problemeFichiers !== null && (
        <p className={`${lignes.length > 0 ? "mt-2 " : ""}text-danger`}>
          Fichiers : {rapport.problemeFichiers}
        </p>
      )}
    </div>
  );
}

function RapportEtat({ rapport }: { rapport: DriveReport }) {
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

          </div>
        );
      })}
    </div>
  );
}

/**
 * Les fichiers audio : les déposer sur Drive, et récupérer ceux des autres.
 *
 * # Ce que fait déjà « Synchroniser », et ce que ce bouton ajoute
 *
 * Chaque synchronisation envoie ce qui manque à l'autre appareil et récupère
 * ce qui manque ici. Ce bouton-ci dépose **toute** la bibliothèque : le miroir
 * complet, qui servira à écouter sans le disque de musique. Vingt gigaoctets au
 * premier envoi, des heures — d'où un geste à part, qu'on peut arrêter.
 *
 * # Pourquoi la progression vient des événements, et pas du bouton
 *
 * Un envoi continue quand on quitte l'écran. En revenant, la carte doit
 * retrouver la barre là où elle en est — ce que seul l'événement envoyé par le
 * cœur, morceau par morceau, peut lui dire.
 */
function Morceaux({ onSynced, occupe }: { onSynced: () => void; occupe: boolean }) {
  const [avancement, setAvancement] = useState<TransferProgress | null>(null);
  const [nature, setNature] = useState<"envoi" | "reception" | null>(null);
  const [bilan, setBilan] = useState<{ nature: "envoi" | "reception"; rapport: DriveFilesReport } | null>(
    null,
  );
  const [erreur, setErreur] = useState<string | null>(null);
  const [arret, setArret] = useState(false);

  useEffect(() => {
    const abonnement = ipc.onSyncTransfer((etat) => {
      // La dernière annonce (fait = total) clôt la barre.
      setAvancement(etat.total > 0 && etat.fait < etat.total ? etat : null);
    });
    return () => {
      void abonnement.then((arreter) => arreter());
    };
  }, []);

  async function lancer(quoi: "envoi" | "reception") {
    setNature(quoi);
    setErreur(null);
    setBilan(null);
    setArret(false);
    try {
      const rapport = quoi === "envoi" ? await ipc.driveSendFiles() : await ipc.driveFetchFiles();
      setBilan({ nature: quoi, rapport });
      if (quoi === "reception" && rapport.recus > 0) onSynced();
    } catch (cause) {
      setErreur(String(cause));
    } finally {
      setNature(null);
      setAvancement(null);
    }
  }

  const enCours = nature !== null || avancement !== null;
  const ratio = avancement !== null && avancement.total > 0 ? avancement.fait / avancement.total : 0;

  return (
    <div className="mt-5 border-t border-line pt-4">
      <h3 className="text-[13px] font-semibold text-ink">Toute la bibliothèque</h3>
      <p className="mt-1 max-w-xl text-[12px] leading-relaxed text-ink-muted">
        « Synchroniser » fait déjà passer les morceaux qui manquent d&apos;un
        côté ou de l&apos;autre. Ici, tu déposes toute ta musique sur Drive :
        le premier envoi peut durer des heures. Tu peux quitter cet écran, il
        continue, et l&apos;arrêter pour reprendre plus tard.
      </p>

      {enCours ? (
        <div className="mt-3">
          <div className="flex items-baseline justify-between gap-3 text-[12px]">
            <span className="truncate text-ink">
              {nature === "reception" ? "Récupération" : nature === "envoi" ? "Envoi" : "Transfert"}
              {avancement !== null ? ` — ${avancement.titre}` : "…"}
            </span>
            {avancement !== null && (
              <span className="numerals shrink-0 text-ink-faint">
                {avancement.fait} / {avancement.total}
              </span>
            )}
          </div>
          <span className="mt-2 block h-1 overflow-hidden rounded-full bg-raised">
            <span
              className="block h-full origin-left rounded-full bg-accent transition-transform duration-300"
              style={{ transform: `scaleX(${ratio})` }}
            />
          </span>
          <button
            type="button"
            disabled={arret}
            onClick={() => {
              setArret(true);
              void ipc.driveStopTransfer();
            }}
            className="pression mt-3 rounded-lg px-3 py-1.5 text-[12px] text-ink-muted hover:text-ink disabled:opacity-50"
          >
            {arret ? "Arrêt après ce morceau…" : "Arrêter"}
          </button>
        </div>
      ) : (
        <div className="mt-3 flex flex-wrap gap-3">
          <button
            type="button"
            disabled={occupe}
            onClick={() => void lancer("envoi")}
            className="rounded-xl border border-line px-4 py-2.5 text-[13px] font-medium text-ink hover:bg-raised disabled:opacity-50"
          >
            Envoyer toute ma bibliothèque
          </button>
        </div>
      )}

      {bilan !== null && <BilanMorceaux nature={bilan.nature} rapport={bilan.rapport} />}

      {erreur !== null && (
        <p className="mt-3 rounded-lg border border-danger/25 bg-danger/5 px-3 py-2.5 text-[12px] leading-relaxed text-danger">
          {erreur}
        </p>
      )}
    </div>
  );
}

function pluriel(n: number, un: string, plusieurs: string): string {
  return `${n} ${n > 1 ? plusieurs : un}`;
}

function BilanMorceaux({
  nature,
  rapport,
}: {
  nature: "envoi" | "reception";
  rapport: DriveFilesReport;
}) {
  const lignes: string[] = [];
  if (nature === "envoi") {
    if (rapport.envoyes > 0) lignes.push(`${pluriel(rapport.envoyes, "morceau déposé", "morceaux déposés")} sur Drive`);
    if (rapport.dejaLa > 0) lignes.push(`${pluriel(rapport.dejaLa, "était déjà là", "étaient déjà là")}`);
  } else {
    if (rapport.recus > 0) lignes.push(`${pluriel(rapport.recus, "morceau récupéré", "morceaux récupérés")} et rangé${rapport.recus > 1 ? "s" : ""}`);
    if (rapport.doublons > 0) lignes.push(`${pluriel(rapport.doublons, "déjà présent", "déjà présents")} sous un autre nom`);
    // Ce n'est pas un échec : l'autre appareil n'a simplement pas encore
    // envoyé ses fichiers. Le dire évite de chercher une panne.
    if (rapport.absents > 0)
      lignes.push(
        `${pluriel(rapport.absents, "morceau pas encore déposé", "morceaux pas encore déposés")} par l'autre appareil — lance « Envoyer mes morceaux » depuis lui`,
      );
  }
  if (lignes.length === 0 && rapport.echecs === 0) {
    lignes.push(nature === "envoi" ? "Drive avait déjà tout." : "Rien ne manquait ici.");
  }

  return (
    <div className="mt-3 rounded-lg border border-accent/25 bg-accent/5 px-3.5 py-3 text-[12px] leading-relaxed text-ink">
      {rapport.interrompu && <p className="font-medium">Arrêté avant la fin — tu peux reprendre où il en était.</p>}
      <ul className="space-y-0.5 text-ink-muted">
        {lignes.map((ligne) => (
          <li key={ligne}>{ligne}</li>
        ))}
      </ul>
      {rapport.echecs > 0 && (
        <p className="mt-2 text-danger">
          {pluriel(rapport.echecs, "échec", "échecs")}
          {rapport.premiereErreur !== null ? ` — ${rapport.premiereErreur}` : ""}
        </p>
      )}
    </div>
  );
}
