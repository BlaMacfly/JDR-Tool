package io.github.blamacfly.jdrtool

import android.graphics.Color
import android.os.Bundle
import android.view.View
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

// Remplace l'activité générée par « tauri android init » (voir
// scripts/ci/android-prepare.sh). Deux différences avec le modèle de Tauri :
//
//  - l'interface de JDR Tool est toujours sombre : les icônes des barres du
//    système sont donc toujours claires, quel que soit le thème du téléphone ;
//  - le contenu ne passe jamais sous la barre d'état, la barre de navigation
//    ou le clavier. La WebView ne signale à la page que l'encoche de l'écran,
//    pas les barres du système : sans cela, l'en-tête ou le pied de page se
//    retrouveraient dessous sur certains appareils.
class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
      navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT)
    )
    super.onCreate(savedInstanceState)

    val content = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val types = WindowInsetsCompat.Type.systemBars() or
        WindowInsetsCompat.Type.displayCutout() or
        WindowInsetsCompat.Type.ime()
      val bars = insets.getInsets(types)
      view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      WindowInsetsCompat.CONSUMED
    }
  }
}
