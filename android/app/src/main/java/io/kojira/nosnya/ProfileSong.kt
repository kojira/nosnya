package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import coil3.compose.AsyncImage
import coil3.compose.AsyncImagePainter
import coil3.request.ImageRequest
import uniffi.nosnya_core.Segment
import uniffi.nosnya_core.songCoverLarge

/** The song of a profile (NIP-38) as it was when its sheet was opened (iOS SongDetail). */
data class SongDetail(val song: String, val segments: List<Segment>, val page: String?, val cover: String?) {
    companion object {
        val Saver = listSaver<SongDetail?, String?>({ s -> if (s == null) emptyList() else listOf(s.song, s.page, s.cover) + StatusSegments.save(s.segments) }) { SongDetail(it[0]!!, StatusSegments.restore(it.drop(3).map { s -> s!! }), it[1], it[2]) }
    }
}

/**
 * The song on a profile, with its cover in the place of ♪ when there is one (iOS ProfileSong).
 * The place is taken before the cover is there. A tap opens its sheet.
 */
@Composable
fun ProfileSong(detail: SongDetail, open: (SongDetail) -> Unit) {
    val label = stringResource(R.string.profile_song, detail.song)
    Row(
        Modifier.clickable(onClickLabel = stringResource(R.string.profile_song_open), role = Role.Button) { open(detail) }.padding(vertical = 6.dp)
            .semantics(mergeDescendants = true) { contentDescription = label },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (detail.cover == null) return@Row SmallStatus(detail.song, detail.segments, lead = "♪ ")
        RemoteImage(detail.cover, 32.dp, RoundedCornerShape(5.dp)) { NoteTile(32.dp, 16.dp) }
        SmallStatus(detail.song, detail.segments)
    }
}

/** The song of a profile, large: its cover, its whole text and a button to its page (iOS SongSheet). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SongSheet(detail: SongDetail, close: () -> Unit) {
    // smaller on a low screen, so that the text below is seen too
    val highest = (LocalConfiguration.current.screenHeightDp * 0.45f).dp
    ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        TextButton(onClick = close, Modifier.align(Alignment.End).padding(horizontal = 8.dp)) { Text(stringResource(R.string.close)) }
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp).padding(bottom = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            BoxWithConstraints(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) { SongCover(detail.cover, minOf(maxWidth, highest)) }
            SelectionContainer {
                StatusText(detail.song, detail.segments, style = MaterialTheme.typography.titleLarge.copy(fontWeight = FontWeight.Bold, textAlign = TextAlign.Center), maxLines = Int.MAX_VALUE)
            }
            detail.page?.let { PageButton(it) }
        }
    }
}

@Composable
private fun PageButton(page: String) {
    val uri = LocalUriHandler.current
    val host = page.toUri().host.orEmpty()
    val apple = host == "music.apple.com"
    FilledTonalButton(onClick = { runCatching { uri.openUri(page) } }, Modifier.fillMaxWidth()) {
        Column(Modifier.padding(vertical = 4.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            Text(stringResource(if (apple) R.string.song_page_apple_music else R.string.song_page), fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
            if (!apple) Text(host, style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center)
        }
    }
}

/** The cover in a square of `side`: the small picture until the large one is there, ♪ when there is none. */
@Composable
private fun SongCover(url: String?, side: Dp) {
    val context = LocalContext.current
    val large = remember(url) { url?.let(::songCoverLarge) }
    var loaded by remember(url) { mutableStateOf(false) }
    Box(Modifier.size(side).clip(RoundedCornerShape(16.dp))) {
        if (!loaded) NoteTile(side, side * 0.35f)
        listOfNotNull(url, large).distinct().forEach { at ->
            AsyncImage(
                model = remember(at) { ImageRequest.Builder(context).data(at).impatient().build() },
                contentDescription = null,
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize(),
                onState = { if (it is AsyncImagePainter.State.Success) loaded = true },
            )
        }
    }
}

@Composable
private fun NoteTile(size: Dp, note: Dp) {
    Box(Modifier.size(size).background(MaterialTheme.colorScheme.surfaceContainerHighest), contentAlignment = Alignment.Center) {
        Icon(Ph.MusicNote, null, Modifier.size(note), tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}
