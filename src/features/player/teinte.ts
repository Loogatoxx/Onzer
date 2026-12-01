/**
 * La teinte d'une pochette, d'après ses pixels RVBA : la moyenne des pixels
 * saturés, assombrie pour garder `ink` lisible au-dessus.
 *
 * Isolée du crochet, sans aucune dépendance, pour être testée par le lanceur
 * de Node (`npm run test:front`) sans navigateur ni canevas.
 */
export function teinteDe(pixels: ArrayLike<number>): string {
  let r = 0;
  let v = 0;
  let b = 0;
  let n = 0;
  let rg = 0;
  let vg = 0;
  let bg = 0;
  let ng = 0;

  for (let i = 0; i + 3 < pixels.length; i += 4) {
    const pr = pixels[i] ?? 0;
    const pv = pixels[i + 1] ?? 0;
    const pb = pixels[i + 2] ?? 0;
    const max = Math.max(pr, pv, pb);
    const min = Math.min(pr, pv, pb);
    rg += pr;
    vg += pv;
    bg += pb;
    ng += 1;
    // Saturé, et ni noir ni blanc : c'est la couleur qu'on retient.
    if (max - min > 40 && max > 40 && min < 225) {
      r += pr;
      v += pv;
      b += pb;
      n += 1;
    }
  }

  // Assez de pixels colorés pour parler de couleur ; sinon le gris moyen.
  const [mr, mv, mb] =
    n >= ng * 0.08 && n > 0 ? [r / n, v / n, b / n] : [rg / Math.max(1, ng), vg / Math.max(1, ng), bg / Math.max(1, ng)];

  // Plafond de luminosité : le titre en `ink` doit rester lisible dessus.
  const plus = Math.max(mr, mv, mb, 1);
  // 110 : même un gris plein à ce plafond garde `ink` à 4,6:1 au-dessus.
  const facteur = Math.min(1, 110 / plus);
  const hex = (x: number) => Math.round(x * facteur).toString(16).padStart(2, "0");
  return `#${hex(mr)}${hex(mv)}${hex(mb)}`;
}

/** Le format d'un fichier d'après son extension : « FLAC », « MP3 ». */
export function formatDuFichier(chemin: string): string {
  // L'extension se lit dans le nom du fichier, jamais dans un dossier :
  // « Artiste/Vol. 2/titre » n'a pas d'extension « 2/TITRE ».
  const nom = chemin.split(/[\\/]/).pop() ?? "";
  const point = nom.lastIndexOf(".");
  return point <= 0 || point === nom.length - 1 ? "Fichier" : nom.slice(point + 1).toUpperCase();
}
