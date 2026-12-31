package io.kojira.nosnya

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withLink
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

/** One entry of assets/licenses.json (scripts/licenses.py); `texts` are indexes into the list's texts. */
private class LicenseItem(val name: String, val version: String, val license: String, val url: String, val texts: List<Int>)

private class LicenseList(val items: List<LicenseItem>, val texts: List<String>)

private fun <T> JSONArray.map(read: JSONArray.(Int) -> T): List<T> = List(length()) { read(it) }

private fun readLicenses(context: Context): LicenseList {
    val json = JSONObject(context.assets.open("licenses.json").bufferedReader().use { it.readText() })
    return LicenseList(
        json.getJSONArray("items").map { i ->
            val o = getJSONObject(i)
            LicenseItem(o.getString("name"), o.getString("version"), o.getString("license"), o.getString("url"), o.getJSONArray("texts").map { getInt(it) })
        },
        json.getJSONArray("texts").map { getString(it) },
    )
}

/** ライセンス from the settings (iOS LicensesView). The list is read when the screen opens, not at launch. */
@Composable
fun LicensesScreen(onBack: () -> Unit) {
    val context = LocalContext.current
    val list by produceState<LicenseList?>(null) { value = withContext(Dispatchers.IO) { readLicenses(context) } }
    var open by rememberSaveable { mutableStateOf<Int?>(null) }
    val scroll = rememberLazyListState()
    val loaded = list
    val item = open?.let { loaded?.items?.getOrNull(it) }
    if (loaded != null && item != null) {
        BackHandler { open = null }
        LicenseTextScreen(item, item.texts.map { loaded.texts[it] }) { open = null }
        return
    }
    Scaffold(topBar = { BackTopBar(stringResource(R.string.licenses), onBack) }) { inner ->
        if (loaded == null) {
            Box(Modifier.fillMaxSize().padding(inner), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
            return@Scaffold
        }
        LazyColumn(Modifier.fillMaxSize().padding(inner), state = scroll) {
            items(loaded.items.size) { i ->
                val it = loaded.items[i]
                Column(Modifier.fillMaxWidth().clickable { open = i }.padding(horizontal = 16.dp, vertical = 10.dp)) {
                    Text(if (it.version.isEmpty()) it.name else "${it.name} ${it.version}")
                    Text(it.license, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                HorizontalDivider(Modifier.padding(start = 16.dp))
            }
        }
    }
}

/** One license in full, laid out a paragraph at a time as it scrolls (some are tens of thousands of characters). */
@Composable
private fun LicenseTextScreen(item: LicenseItem, texts: List<String>, onBack: () -> Unit) {
    // null stands for the line between two texts
    val paragraphs = remember(item) { texts.flatMapIndexed { i, t -> (if (i == 0) emptyList() else listOf(null)) + t.split("\n\n") } }
    val link = MaterialTheme.colorScheme.primary
    Scaffold(topBar = { BackTopBar(item.name, onBack) }) { inner ->
        SelectionContainer(Modifier.fillMaxSize().padding(inner)) {
            LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                if (item.url.isNotEmpty()) item {
                    Text(buildAnnotatedString {
                        withLink(LinkAnnotation.Url(item.url, TextLinkStyles(SpanStyle(color = link)))) { append(item.url) }
                    }, style = MaterialTheme.typography.bodySmall)
                }
                items(paragraphs) {
                    if (it == null) HorizontalDivider() else Text(it, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}
