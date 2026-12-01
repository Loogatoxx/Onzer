import { useEffect, useState } from "react";

import { ipc } from "@/lib/ipc";
import { teinteDe } from "./teinte";

/**
 * La teinte dominante d'une pochette, pour en colorer le fond du lecteur.
 *
 * # Pourquoi c'est le seul endroit coloré de l'application
 *
 * Le châssis d'Onzer est neutre (MASTER.md) : la seule couleur vive est celle
 * de la musique qui passe. Le grand lecteur la prend à la pochette, comme
 * Spotify le fait sur ses pages, et la change en 400 ms quand le morceau
 * change — c'est le mouvement signature de la charte.
 *
 * # Comment la teinte est choisie
 *
 * L'image est réduite à 24 × 24 pixels dans un canevas, puis on fait la
 * moyenne des pixels **saturés** seulement. Une moyenne de tous les pixels
 * rendrait un gris boueux pour la plupart des pochettes (fond noir, sujet
 * coloré) ; écarter les pixels presque gris garde la couleur qu'on retient en
 * regardant la pochette. Une pochette sans couleur rend son gris moyen.
 *
 * La teinte est ensuite assombrie : posée sous un texte clair, elle doit
 * laisser l'encre lisible (luminance plafonnée).
 *
 * # Pourquoi le canevas n'est pas « souillé »
 *
 * Les pochettes arrivent en URI `data:` (voir `Artwork`), de la même origine
 * que la page : le navigateur laisse donc lire leurs pixels.
 */
const cache = new Map<string, string | null>();

export function useTeintePochette(hash: string | null): string | null {
  const [teinte, setTeinte] = useState<string | null>(() =>
    hash === null ? null : (cache.get(hash) ?? null),
  );

  useEffect(() => {
    if (hash === null) {
      setTeinte(null);
      return;
    }
    const connue = cache.get(hash);
    if (connue !== undefined) {
      setTeinte(connue);
      return;
    }

    let annule = false;
    void ipc
      .artworkDataUri(hash)
      .catch(() => null)
      .then((uri) => (uri === null ? null : mesurer(uri)))
      .then((resultat) => {
        cache.set(hash, resultat);
        if (!annule) setTeinte(resultat);
      });
    return () => {
      annule = true;
    };
  }, [hash]);

  return teinte;
}

const COTE = 24;

function mesurer(uri: string): Promise<string | null> {
  return new Promise((resoudre) => {
    const image = new Image();
    image.onload = () => {
      const canevas = document.createElement("canvas");
      canevas.width = COTE;
      canevas.height = COTE;
      const contexte = canevas.getContext("2d", { willReadFrequently: true });
      if (contexte === null) return resoudre(null);

      contexte.drawImage(image, 0, 0, COTE, COTE);
      let pixels: Uint8ClampedArray;
      try {
        pixels = contexte.getImageData(0, 0, COTE, COTE).data;
      } catch {
        return resoudre(null);
      }
      resoudre(teinteDe(pixels));
    };
    image.onerror = () => resoudre(null);
    image.src = uri;
  });
}
