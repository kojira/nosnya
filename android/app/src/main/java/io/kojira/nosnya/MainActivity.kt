package io.kojira.nosnya

import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.content.res.Resources
import android.os.Bundle
import android.os.SystemClock
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import java.util.Locale
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    /** the app language this activity was made with; a change recreates it */
    private var madeWith: String? = null

    override fun attachBaseContext(base: Context) {
        val language = base.getSharedPreferences("settings", Context.MODE_PRIVATE).getString("appLanguage", "system") ?: "system"
        madeWith = language
        super.attachBaseContext(localized(base, language))
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val model = (application as NosnyaApplication).model
        model.start(TestHooks.from(intent), savedInstanceState?.getBundle(ONBOARDING))
        // not again when the activity is made anew or comes back from the list of recent apps
        if (savedInstanceState == null && intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) model.push?.let { PushAlerts.opened(intent, it) }
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.RESUMED) {
                while (true) {
                    delay(ShownPosts.EVERY)
                    model.shownPosts.look(SystemClock.elapsedRealtime())
                }
            }
        }
        setContent {
            val settings = model.settings
            LaunchedEffect(settings.language) { if (settings.language != madeWith) recreate() }
            val dark = when (settings.appearance) {
                "light" -> false
                "dark" -> true
                else -> isSystemInDarkTheme()
            }
            val scheme = if (dark) darkColorScheme(primary = Theme.accentDark) else lightColorScheme(primary = Theme.accentLight)
            // the app's own 5 sizes; the system font scale only when asked (iOS .large ... .accessibility2)
            val density = LocalDensity.current
            val fontScale = if (settings.followSystemFont) density.fontScale.coerceIn(1f, 2f) else 1f
            CompositionLocalProvider(LocalDensity provides Density(density.density, fontScale), LocalDarkTheme provides dark) {
                MaterialTheme(colorScheme = scheme, typography = Theme.typography) {
                    OnboardingGate(model) { RootScreen(model) }
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        (application as NosnyaApplication).model.push?.let { PushAlerts.opened(intent, it) }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        (application as NosnyaApplication).model.onboarding?.let { outState.putBundle(ONBOARDING, it.save()) }
    }

    override fun onDestroy() {
        super.onDestroy()
        if (isFinishing) (application as NosnyaApplication).model.composerTrays.closeAll()
    }

    override fun onStart() {
        super.onStart()
        (application as NosnyaApplication).model.music.appeared()
    }

    override fun onResume() {
        super.onResume()
        // back in the foreground: retry relays that gave up while we were away
        (application as NosnyaApplication).model.engine.retryRelays()
    }

    override fun onStop() {
        super.onStop()
        // the app may be ended any time from here on
        val model = (application as NosnyaApplication).model
        model.engine.saveShownPosts()
        model.music.left()
    }

    companion object {
        private const val ONBOARDING = "onboarding"

        /** The app language over the system one (iOS AppLanguage); "system" keeps the device's. */
        fun localized(base: Context, language: String): Context {
            val locale = when (language) {
                "ja" -> Locale.JAPANESE
                "en" -> Locale.ENGLISH
                else -> null
            }
            // dates and the like follow the language too; back to the device's when "system"
            appLocale = locale ?: Resources.getSystem().configuration.locales[0]
            Locale.setDefault(appLocale)
            if (locale == null) return base
            val config = Configuration(base.resources.configuration)
            config.setLocale(locale)
            return base.createConfigurationContext(config)
        }
    }
}
