package io.kojira.nosnya

import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager
import androidx.compose.foundation.Image
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp

/**
 * The app icons (iOS alternate icons): each is a launcher activity-alias in the
 * manifest, and choosing one enables it and disables the others.
 */
object AppIcons {
    /** alias class name, preview image, label; the first is the default (iOS AppIcon = ふきだしねこ) */
    val all = listOf(
        Triple("LauncherDefault", R.drawable.app_icon_preview_f2, R.string.icon_chat_cat),
        Triple("LauncherF1", R.drawable.app_icon_preview_f1, R.string.icon_whisker_cat),
        Triple("LauncherF3", R.drawable.app_icon_preview_f3, R.string.icon_signal_cat),
    )

    private fun component(context: Context, alias: String) = ComponentName(context, "${context.packageName}.$alias")

    fun current(context: Context): String = all.map { it.first }.firstOrNull { alias ->
        val state = context.packageManager.getComponentEnabledSetting(component(context, alias))
        state == PackageManager.COMPONENT_ENABLED_STATE_ENABLED ||
            (state == PackageManager.COMPONENT_ENABLED_STATE_DEFAULT && alias == all.first().first)
    } ?: all.first().first

    fun choose(context: Context, alias: String) {
        val pm = context.packageManager
        // enable the new one first, so there is always a launcher entry
        pm.setComponentEnabledSetting(component(context, alias), PackageManager.COMPONENT_ENABLED_STATE_ENABLED, PackageManager.DONT_KILL_APP)
        all.map { it.first }.filter { it != alias }.forEach {
            pm.setComponentEnabledSetting(component(context, it), PackageManager.COMPONENT_ENABLED_STATE_DISABLED, PackageManager.DONT_KILL_APP)
        }
    }
}

/** Settings: the app icon choices with previews (iOS AppIconPicker). */
@Composable
fun AppIconPicker() {
    val context = LocalContext.current
    var current by remember { mutableStateOf(AppIcons.current(context)) }
    val accent = MaterialTheme.colorScheme.primary
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
        AppIcons.all.forEach { (alias, preview, label) ->
            val chosen = current == alias
            Column(
                Modifier.clickable { AppIcons.choose(context, alias); current = AppIcons.current(context) },
                horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                val shape = RoundedCornerShape(13.dp)
                Image(painterResource(preview), null, Modifier.size(60.dp).clip(shape).border(3.dp, if (chosen) accent else Color.Transparent, shape))
                Text(stringResource(label), style = MaterialTheme.typography.labelSmall, color = if (chosen) accent else MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}
