package io.kojira.nosnya

import android.text.format.Formatter
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material.icons.outlined.Inventory2
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import android.widget.Toast
import coil3.SingletonImageLoader
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Settings → キャッシュ: what each on-device cache takes, cleared one at a time (iOS CacheSettingsView).
 * Link cards and the database are measured and cleared by the core; pictures by Coil (its disk cache keeps a journal).
 */
@Composable
fun CacheSettingsScreen(model: AppModel, onBack: () -> Unit) {
    val context = LocalContext.current
    val engine = model.engine
    val scope = rememberCoroutineScope()
    var images by remember { mutableStateOf<Long?>(null) }
    var cards by remember { mutableStateOf<Long?>(null) }
    var database by remember { mutableStateOf<Long?>(null) }
    var resetPending by remember { mutableStateOf(false) }
    var confirmDatabase by remember { mutableStateOf(false) }
    val deleteFailed = stringResource(R.string.delete_failed_short)

    suspend fun measure() {
        withContext(Dispatchers.IO) {
            images = SingletonImageLoader.get(context).diskCache?.size ?: 0
            cards = engine.linkCardCacheBytes().toLong()
            database = engine.databaseBytes().toLong()
            resetPending = engine.databaseResetPending()
        }
    }
    LaunchedEffect(Unit) { measure() }

    Scaffold(topBar = { BackTopBar(stringResource(R.string.cache), onBack) }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).verticalScroll(rememberScrollState())) {
            FormSection(footer = stringResource(R.string.cache_reload_footer)) {
                CacheRow(stringResource(R.string.cache_images), Icons.Outlined.Image, images) {
                    scope.launch {
                        withContext(Dispatchers.IO) {
                            val loader = SingletonImageLoader.get(context)
                            loader.memoryCache?.clear()
                            loader.diskCache?.clear()
                        }
                        measure()
                    }
                }
                CacheRow(stringResource(R.string.link_cards), Icons.Outlined.Link, cards) {
                    scope.launch {
                        withContext(Dispatchers.IO) { engine.clearLinkCardCache() }
                        measure()
                    }
                }
            }
            FormSection(footer = stringResource(R.string.database_reset_footer)) {
                if (resetPending) {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        CacheLabel(stringResource(R.string.posts_and_profiles), Icons.Outlined.Inventory2, Modifier.weight(1f))
                        Text(stringResource(R.string.empties_on_next_launch), color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    TextButton(onClick = {
                        engine.cancelDatabaseReset()
                        resetPending = engine.databaseResetPending()
                    }) { Text(stringResource(R.string.cancel_reset)) }
                } else {
                    CacheRow(stringResource(R.string.posts_and_profiles), Icons.Outlined.Inventory2, database) { confirmDatabase = true }
                }
            }
        }
    }
    if (confirmDatabase) {
        AlertDialog(
            onDismissRequest = { confirmDatabase = false },
            title = { Text(stringResource(R.string.empty_database_title)) },
            text = { Text(stringResource(R.string.empty_database_message)) },
            confirmButton = {
                TextButton(onClick = {
                    confirmDatabase = false
                    runCatching { engine.resetDatabaseOnRestart() }.onFailure { Toast.makeText(context, deleteFailed, Toast.LENGTH_SHORT).show() }
                    resetPending = engine.databaseResetPending()
                }) { Text(stringResource(R.string.empty_on_next_launch), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton(onClick = { confirmDatabase = false }) { Text(stringResource(R.string.stop)) } },
        )
    }
}

@Composable
private fun CacheLabel(title: String, icon: ImageVector, modifier: Modifier = Modifier) {
    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        Icon(icon, null, Modifier.size(20.dp), tint = MaterialTheme.colorScheme.primary)
        Box(Modifier.size(10.dp))
        Text(title)
    }
}

/** "icon title … size 🗑" (iOS CacheSettingsView.row); the trash is off while measuring or empty. */
@Composable
private fun CacheRow(title: String, icon: ImageVector, bytes: Long?, clear: () -> Unit) {
    val context = LocalContext.current
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        CacheLabel(title, icon, Modifier.weight(1f))
        Text(bytes?.let { Formatter.formatShortFileSize(context, it) } ?: "…", color = MaterialTheme.colorScheme.onSurfaceVariant)
        IconButton(onClick = clear, enabled = bytes != null && bytes > 0) {
            Icon(Icons.Outlined.Delete, stringResource(R.string.delete_cache, title), tint = if (bytes != null && bytes > 0) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}
