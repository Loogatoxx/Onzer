package com.loogatoxx.onzer

import android.content.Context
import android.content.Intent
import androidx.activity.result.IntentSenderRequest
import com.google.android.gms.auth.api.identity.AuthorizationRequest
import com.google.android.gms.auth.api.identity.AuthorizationResult
import com.google.android.gms.auth.api.identity.Identity
import com.google.android.gms.common.api.Scope
import java.lang.ref.WeakReference

/**
 * La connexion à Google Drive, côté téléphone.
 *
 * # Pourquoi ce n'est pas le même mécanisme que sur le Mac
 *
 * Sur le Mac, Onzer ouvre la page de Google dans le navigateur et garde lui-même
 * un jeton de rafraîchissement dans le Trousseau. Sur Android, ce sont les
 * **services Google Play** qui gardent l'autorisation : ils connaissent déjà le
 * compte du téléphone, présentent l'écran de consentement natif, et renouvellent
 * le jeton d'accès quand on le redemande. Onzer n'a donc aucun secret à ranger —
 * ce qu'on ne possède pas, on ne peut pas le laisser fuir.
 *
 * # Comment Google reconnaît Onzer
 *
 * Par le nom du paquet et l'empreinte de la clé qui a signé l'APK, déclarés dans
 * l'identifiant « Onzer Android » du projet Google Cloud. Une version signée
 * d'une autre clé — celle de débogage, par exemple — sera refusée.
 *
 * # Le chemin d'une demande
 *
 * Rust appelle [demander] avec un numéro ; la réponse revient toujours par
 * [natifJeton] avec ce même numéro, qu'elle soit un jeton ou une erreur. Une
 * demande sans réponse laisserait Rust attendre jusqu'à son délai.
 */
object GoogleDrive {
  /** Le seul droit demandé : les fichiers qu'Onzer crée lui-même. */
  private const val SCOPE = "https://www.googleapis.com/auth/drive.file"

  /**
   * L'activité visible, pour présenter l'écran de consentement.
   *
   * Faible : garder une activité détruite en mémoire la ferait fuir, avec tout
   * ce qu'elle tient — la WebView entière.
   */
  @Volatile private var activite: WeakReference<MainActivity>? = null

  /** La demande qui attend le retour de l'écran de consentement. */
  @Volatile private var enAttente: Long? = null

  fun attacher(activite: MainActivity) {
    this.activite = WeakReference(activite)
  }

  private fun requete(): AuthorizationRequest =
    AuthorizationRequest.builder().setRequestedScopes(listOf(Scope(SCOPE))).build()

  /**
   * Demande un jeton d'accès.
   *
   * @param interactif autorise l'écran de consentement. Sans lui, une
   *   autorisation absente ou retirée rend une erreur au lieu d'ouvrir quoi que
   *   ce soit : une synchronisation lancée en arrière-plan ne doit jamais faire
   *   surgir une fenêtre.
   */
  @JvmStatic
  fun demander(contexte: Context, interactif: Boolean, numero: Long) {
    val visible = activite?.get()
    // L'activité si on l'a — elle peut présenter le consentement ; le contexte
    // de l'application sinon, qui suffit pour un jeton déjà accordé.
    val client = Identity.getAuthorizationClient(visible ?: contexte)

    client
      .authorize(requete())
      .addOnSuccessListener { resultat ->
        if (!resultat.hasResolution()) {
          rendre(numero, resultat)
          return@addOnSuccessListener
        }

        val intention = resultat.pendingIntent
        val lanceur = visible?.lanceurDrive
        if (!interactif || intention == null || lanceur == null) {
          natifJeton(numero, null, "reconnexion nécessaire")
          return@addOnSuccessListener
        }

        enAttente = numero
        try {
          lanceur.launch(IntentSenderRequest.Builder(intention.intentSender).build())
        } catch (e: Exception) {
          enAttente = null
          natifJeton(numero, null, "écran de consentement impossible à ouvrir : ${e.message}")
        }
      }
      .addOnFailureListener { e -> natifJeton(numero, null, e.message ?: "refus de Google") }
  }

  /** Le retour de l'écran de consentement, transmis par l'activité. */
  fun recevoir(contexte: Context, donnees: Intent?) {
    val numero = enAttente ?: return
    enAttente = null

    if (donnees == null) {
      natifJeton(numero, null, "connexion à Google annulée.")
      return
    }

    try {
      val resultat = Identity.getAuthorizationClient(contexte).getAuthorizationResultFromIntent(donnees)
      rendre(numero, resultat)
    } catch (e: Exception) {
      natifJeton(numero, null, e.message ?: "connexion à Google annulée.")
    }
  }

  private fun rendre(numero: Long, resultat: AuthorizationResult) {
    val jeton = resultat.accessToken
    if (jeton.isNullOrEmpty()) {
      natifJeton(numero, null, "Google n'a pas accordé l'accès au Drive.")
    } else {
      natifJeton(numero, jeton, null)
    }
  }

  /** La réponse, vers Rust. Exactement un appel par demande. */
  @JvmStatic private external fun natifJeton(numero: Long, jeton: String?, erreur: String?)
}
