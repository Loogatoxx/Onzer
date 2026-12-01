package com.loogatoxx.onzer

import android.Manifest
import android.content.Intent
import android.graphics.Color
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.Settings
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat

/**
 * Point d'entrée Android.
 *
 * # Deux autorisations, deux natures
 *
 * `READ_MEDIA_AUDIO` s'accorde d'un bouton et suffit à **lister** les
 * fichiers. Elle ne suffit pas à les ouvrir ni à les déplacer : le stockage
 * cantonné réserve cela à MediaStore. Or Onzer range les morceaux par artiste,
 * année et album — déplacer des fichiers est le cœur de ce qu'il fait. Sans
 * plus, les 2699 fichiers trouvés rendaient tous « Operation not permitted ».
 *
 * `MANAGE_EXTERNAL_STORAGE` lève cette limite. Elle ne s'accorde pas d'un
 * bouton : le système exige que l'utilisateur ouvre ses réglages et l'active
 * lui-même. On l'y emmène directement plutôt que de le laisser chercher.
 */
class MainActivity : TauriActivity() {
  companion object {
    /** `--color-base` de la feuille de style (MASTER.md) : #0b0c0e. */
    private val FOND = Color.rgb(11, 12, 14)
  }

  /**
   * Le retour de l'écran de consentement de Google.
   *
   * # Pourquoi il est enregistré dans `onCreate`
   *
   * Android n'accepte d'enregistrer un lanceur qu'avant que l'activité ne soit
   * visible. L'enregistrer au moment de la demande — ce qui serait plus naturel —
   * lève une exception si l'utilisateur est déjà sur l'écran.
   */
  var lanceurDrive: ActivityResultLauncher<IntentSenderRequest>? = null
    private set

  override fun onCreate(savedInstanceState: Bundle?) {
    // # Pourquoi la barre d'état est peinte à la main
    //
    // `enableEdgeToEdge()` étend bien la page sous les barres système, mais
    // les laisse sur leur fond par défaut — un noir qui n'est pas le nôtre.
    // Deux noirs voisins se voient : la barre se détache au lieu de
    // prolonger l'application. On lui donne donc exactement `--color-base`.
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.dark(FOND),
      navigationBarStyle = SystemBarStyle.dark(FOND),
    )
    super.onCreate(savedInstanceState)
    lanceurDrive =
      registerForActivityResult(ActivityResultContracts.StartIntentSenderForResult()) { retour ->
        GoogleDrive.recevoir(this, retour.data)
      }
    GoogleDrive.attacher(this)
    garderLaMusiqueAuRetour()
    demanderLAccesALaMusique()
    demanderLAccesComplet()
  }

  /**
   * Le bouton Retour, au bout de l'historique, range Onzer au lieu de le fermer.
   *
   * # Pourquoi
   *
   * Par défaut, Android **détruit** l'activité quand on revient en arrière
   * depuis la première page : la session média part avec elle, et la musique
   * s'arrête au milieu d'un morceau. Spotify, lui, se range en arrière-plan et
   * continue de jouer — c'est ce que la main attend d'un lecteur. Revenir
   * ensuite rouvre l'application telle qu'on l'avait laissée, au lieu de la
   * reconstruire (et de rejouer son démarrage, d'où venaient des relances
   * capricieuses).
   *
   * # Pourquoi l'ordre suffit
   *
   * Les rappels de retour sont servis du dernier inscrit au premier. Celui de
   * Wry, inscrit plus tard (à la création de la WebView), passe donc d'abord :
   * il remonte l'historique de la page tant qu'il peut. Quand il ne peut plus,
   * il se désactive et relance le retour — qui tombe alors ici.
   */
  private fun garderLaMusiqueAuRetour() {
    onBackPressedDispatcher.addCallback(
      this,
      object : OnBackPressedCallback(true) {
        override fun handleOnBackPressed() {
          moveTaskToBack(true)
        }
      },
    )
  }

  private fun demanderLAccesALaMusique() {
    // Android 13 a scindé l'ancienne permission de stockage par type de
    // média. Demander la mauvaise sur la mauvaise version ne fait rien.
    val permission =
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        Manifest.permission.READ_MEDIA_AUDIO
      } else {
        Manifest.permission.READ_EXTERNAL_STORAGE
      }

    val accordee =
      ContextCompat.checkSelfPermission(this, permission) == PackageManager.PERMISSION_GRANTED

    if (!accordee) {
      ActivityCompat.requestPermissions(this, arrayOf(permission), 1)
    }
  }

  private fun demanderLAccesComplet() {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
    if (Environment.isExternalStorageManager()) return

    // On vise directement la page de l'application : la page générale oblige
    // à retrouver Onzer dans une liste de deux cents entrées.
    val intention =
      Intent(
        Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
        Uri.parse("package:$packageName"),
      )

    runCatching { startActivity(intention) }
      .onFailure { startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION)) }
  }
}
