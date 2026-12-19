package io.kojira.nosnya

import android.graphics.Bitmap
import android.widget.Toast
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.filled.Group
import androidx.compose.material.icons.filled.PlayCircle
import androidx.compose.material.icons.filled.StopCircle
import androidx.compose.material.icons.outlined.Collections
import androidx.compose.material.icons.outlined.EmojiEmotions
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.nosnya_core.ReactionCount
import uniffi.nosnya_core.StudioVersion
import uniffi.nosnya_core.auditionScore
import uniffi.nosnya_core.drawDecode

/** token prefix of songs started from the gallery (stopped when the gallery goes away) */
const val GALLERY_PLAY_PREFIX = "gallery:"

/** A drawing's picture on white, rendered off the main thread at `side` pixels (iOS DrawingThumb). */
@Composable
fun DrawingThumb(content: String, modifier: Modifier = Modifier, side: Float = 360f) {
    var img by remember(content) { mutableStateOf<Bitmap?>(null) }
    LaunchedEffect(content) {
        img = withContext(Dispatchers.Default) { drawDecode(content)?.let { DrawRender.bitmap(it, side, pixelSharp = true) } }
    }
    ThumbBox(img, modifier)
}

/** white rounded square with the picture fitted in, pixels kept sharp */
@Composable
fun ThumbBox(img: Bitmap?, modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth().aspectRatio(1f).clip(RoundedCornerShape(12.dp)).background(Color.White), contentAlignment = Alignment.Center) {
        img?.let { Image(it.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit, filterQuality = FilterQuality.None) }
    }
}

/** One gallery work: the picture, the play button, title, authors and reactions (iOS GalleryCard). */
@Composable
fun GalleryCard(row: GalleryWork, onOpen: () -> Unit) {
    val actions = LocalRichTextActions.current
    val untitled = stringResource(R.string.untitled)
    val drawingFirst = row.opensDrawing
    val text = if (drawingFirst) row.drawing?.title else row.music?.title
    val title = if (text.isNullOrEmpty()) untitled else text
    val d = row.drawing
    val m = row.music
    val author = when {
        drawingFirst && d != null -> Triple(d.author, d.pubkey, d.picture)
        m != null -> Triple(m.author, m.owner, row.musicPicture)
        else -> Triple("", "", null)
    }
    // reactions go to the version the card opens
    val target = when {
        drawingFirst && d != null -> d.id to d.pubkey
        m != null -> m.id to m.owner
        else -> row.id to ""
    }
    val label = stringResource(R.string.work_open_label, title, author.first)
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(MaterialTheme.colorScheme.surfaceContainerHigh)
            .clickable(onClickLabel = label, onClick = onOpen).padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        if (d != null) {
            Box {
                DrawingThumb(d.content, side = 720f)
                if (row.scenes > 1) {
                    val scenes = stringResource(R.string.scene_count, row.scenes)
                    Row(
                        Modifier.align(Alignment.TopEnd).padding(6.dp).clip(CircleShape).background(MaterialTheme.colorScheme.surface.copy(alpha = 0.8f))
                            .padding(horizontal = 6.dp, vertical = 3.dp).semantics { contentDescription = scenes },
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(Icons.Outlined.Collections, null, Modifier.size(12.dp))
                        Text(row.scenes.toString(), style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold)
                    }
                }
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            if (m != null) GalleryPlayButton(row.id, m)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(title, style = MaterialTheme.typography.titleMedium, maxLines = 2,
                        color = if (title == untitled) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface)
                    if ((d?.collab ?: "none") != "none") Icon(Icons.Filled.Group, null, Modifier.size(14.dp), tint = MaterialTheme.colorScheme.primary)
                }
                AuthorLine(author.first, author.second, author.third) { actions.openProfile(author.second) }
                // a drawing set to someone else's song also names the song's author
                if (drawingFirst && m != null && m.owner != author.second) {
                    AuthorLine(m.author, m.owner, row.musicPicture) { actions.openProfile(m.owner) }
                }
            }
            Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, null, tint = MaterialTheme.colorScheme.outline)
        }
        WorkReactions(target.first, target.second, compact = true)
    }
}

/** avatar and name; taps open the profile (iOS AuthorLine, tight tap area) */
@Composable
fun AuthorLine(name: String, pubkey: String, picture: String?, open: () -> Unit) {
    Row(Modifier.clickable(onClick = open), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Avatar(picture, pubkey, name, 16.dp, LocalDarkTheme.current)
        Text(name, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
    }
}

/** Plays the work's song at once; the version's score already layers every track from the root (iOS GalleryPlayButton). */
@Composable
private fun GalleryPlayButton(workId: String, song: StudioVersion) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var loading by remember { mutableStateOf(false) }
    val token = GALLERY_PLAY_PREFIX + workId
    val playing = SongPlayer.owner == token
    val unreadable = stringResource(R.string.song_unreadable)
    Box(Modifier.size(44.dp), contentAlignment = Alignment.Center) {
        if (loading) CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
        else PlayStopButton(playing) {
            if (playing) { SongPlayer.stop(); return@PlayStopButton }
            loading = true
            scope.launch {
                val audio = withContext(Dispatchers.Default) { auditionScore(song.score) }
                loading = false
                if (audio == null) Toast.makeText(context, unreadable, Toast.LENGTH_SHORT).show() else SongPlayer.play(audio, token)
            }
        }
    }
}

/** the round play / stop button of song cards */
@Composable
fun PlayStopButton(playing: Boolean, size: androidx.compose.ui.unit.Dp = 40.dp, onClick: () -> Unit) {
    val label = stringResource(if (playing) R.string.song_stop else R.string.song_play)
    IconButton(onClick, Modifier.size(size + 4.dp).semantics { contentDescription = label }) {
        Icon(if (playing) Icons.Filled.StopCircle else Icons.Filled.PlayCircle, null, Modifier.size(size), tint = MaterialTheme.colorScheme.primary)
    }
}

/** Reaction chips of a work and the add button (iOS WorkReactions). */
@Composable
fun WorkReactions(id: String, author: String, compact: Boolean = false) {
    val model = LocalAppModel.current
    var reactions by remember(id) { mutableStateOf<List<ReactionCount>>(emptyList()) }
    var version by remember { mutableStateOf(0uL) }
    LaunchedEffect(model.tick) { version = model.engine.reactionsVersion() }
    LaunchedEffect(id, version) {
        val found = model.read { it.workReactions(listOf(id))[id] ?: emptyList() }
        if (found != reactions) reactions = found
    }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        ReactionRow(if (compact) reactions.take(4) else reactions, id, author, Modifier.weight(1f, fill = false))
        if (model.canPost) {
            IconButton({ model.reactionTarget = ReactionTarget(id, author) }, Modifier.size(32.dp)) {
                Icon(Icons.Outlined.EmojiEmotions, stringResource(R.string.pick_reaction), Modifier.size(if (compact) 16.dp else 20.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}
