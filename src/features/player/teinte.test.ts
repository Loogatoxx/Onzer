// Tests des fonctions pures du lecteur, lancés par Node lui-même :
//   npm run test:front
// Aucun cadre de test à installer : `node:test` et les types effacés à la
// volée suffisent pour des fonctions sans DOM.
import assert from "node:assert/strict";
import { test } from "node:test";

import { formatDuFichier, teinteDe } from "./teinte.ts";

/** Une image unie de `n` pixels. */
function unie(r: number, v: number, b: number, n = 64): number[] {
  return Array.from({ length: n }, () => [r, v, b, 255]).flat();
}

function luminosite(hex: string): number {
  return Math.max(
    Number.parseInt(hex.slice(1, 3), 16),
    Number.parseInt(hex.slice(3, 5), 16),
    Number.parseInt(hex.slice(5, 7), 16),
  );
}

test("une pochette rouge donne une teinte rouge, assombrie sous le plafond", () => {
  const teinte = teinteDe(unie(220, 30, 30));
  assert.match(teinte, /^#[0-9a-f]{6}$/);
  assert.ok(luminosite(teinte) <= 110, `trop claire : ${teinte}`);
  assert.ok(Number.parseInt(teinte.slice(1, 3), 16) > Number.parseInt(teinte.slice(3, 5), 16));
});

test("le noir d'un fond ne noie pas la couleur du sujet", () => {
  // 90 % de noir, 10 % de bleu vif : on retient le bleu, pas un gris boueux.
  const pixels = [...unie(0, 0, 0, 90), ...unie(30, 60, 230, 10)];
  const teinte = teinteDe(pixels);
  assert.ok(Number.parseInt(teinte.slice(5, 7), 16) > Number.parseInt(teinte.slice(1, 3), 16));
});

test("une pochette blanche reste lisible sous l'encre claire", () => {
  assert.ok(luminosite(teinteDe(unie(255, 255, 255))) <= 110);
});

test("données vides ou tronquées : une couleur valide, pas d'exception", () => {
  assert.equal(teinteDe([]), "#000000");
  assert.match(teinteDe([10, 20]), /^#[0-9a-f]{6}$/);
});

test("le format se lit dans le nom du fichier, jamais dans un dossier", () => {
  assert.equal(formatDuFichier("Damso/2024 - J'AI MENTI/05 - Mony.mp3"), "MP3");
  assert.equal(formatDuFichier("a/b.flac"), "FLAC");
  assert.equal(formatDuFichier("Artiste/Vol. 2/titre"), "Fichier");
  assert.equal(formatDuFichier("C:\\Musique\\x.M4A"), "M4A");
  assert.equal(formatDuFichier(""), "Fichier");
  assert.equal(formatDuFichier(".cache"), "Fichier");
  assert.equal(formatDuFichier("fin."), "Fichier");
  assert.equal(formatDuFichier("🎵 « titre ».opus"), "OPUS");
});
