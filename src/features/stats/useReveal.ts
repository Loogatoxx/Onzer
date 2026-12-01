import { useRef } from "react";

/**
 * Ancienne apparition au défilement, désormais immobile.
 *
 * # Pourquoi elle ne fait plus rien
 *
 * La charte « Bande master » (MASTER.md) l'interdit : rien ne se révèle au
 * défilement. Une section qui attend d'être vue pour apparaître laisse un vide
 * à qui fait défiler vite, à la vignette, à la capture — et fait de la page
 * une suite d'effets plutôt qu'un document. Le bilan est donc complet dès
 * l'affichage.
 *
 * Le crochet garde sa forme (`ref`, `className`) pour que les sections qui
 * l'appellent n'aient pas à changer ; `delayMs` est ignoré.
 */
export function useReveal<T extends HTMLElement>(_delayMs = 0) {
  const ref = useRef<T>(null);
  return { ref, className: "" };
}
