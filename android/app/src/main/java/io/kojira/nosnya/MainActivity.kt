package io.kojira.nosnya

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val model = (application as NosnyaApplication).model
        setContent {
            val scheme = if (isSystemInDarkTheme()) {
                darkColorScheme(primary = Theme.accentDark)
            } else {
                lightColorScheme(primary = Theme.accentLight)
            }
            MaterialTheme(colorScheme = scheme) {
                ChannelListScreen(model)
            }
        }
    }
}
