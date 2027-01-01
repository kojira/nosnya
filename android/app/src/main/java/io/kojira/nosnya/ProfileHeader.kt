package io.kojira.nosnya

import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import kotlinx.coroutines.delay
import uniffi.nosnya_core.Profile
import uniffi.nosnya_core.ProfileBadge

/**
 * The top of a profile (iOS ProfileView.header): banner and icon, names, follow
 * state, npub, the follow / edit buttons, about, follow counts and every other
 * kind 0 field.
 */
@Composable
fun ProfileHeader(
    model: AppModel, p: Profile, badges: List<ProfileBadge>, busy: Boolean, error: String?, relayCount: Int?, onBadge: (ProfileBadge) -> Unit, onChooseBadges: () -> Unit,
    onFollow: () -> Unit, onStats: () -> Unit, onEdit: () -> Unit, onStatus: () -> Unit, onFollows: () -> Unit, onFollowers: () -> Unit, onRelays: () -> Unit, onBirthday: () -> Unit, onPushSettings: () -> Unit,
) {
    val dark = LocalDarkTheme.current
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    var viewer by remember { mutableStateOf<String?>(null) }
    Column(Modifier.fillMaxWidth()) {
        Box(Modifier.padding(bottom = 30.dp)) {
            // a fixed-height box: the banner never sizes the layout
            Box(Modifier.fillMaxWidth().height(96.dp).background(Brush.linearGradient(listOf(Theme.colorFor(p.pubkey, dark).copy(alpha = 0.6f), MaterialTheme.colorScheme.primary.copy(alpha = 0.5f))))) {
                p.banner?.let { b ->
                    AsyncImage(model = b, contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxWidth().height(96.dp).clickable { viewer = b })
                }
            }
            Box(
                Modifier.padding(start = 16.dp).offset(y = 60.dp).border(3.dp, MaterialTheme.colorScheme.surface, CircleShape)
                    .clickable(enabled = p.picture != null) { viewer = p.picture },
            ) { Avatar(p.picture, p.pubkey, p.name, 72.dp, dark) }
        }
        Column(Modifier.padding(horizontal = 16.dp).padding(bottom = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Spacer(Modifier.height(8.dp))
            Text(p.name, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
            // our petname is shown; their own name stays visible, small
            if (p.petname != null && p.profileName.isNotEmpty() && p.profileName != p.name) Small(p.profileName)
            if (p.isMe && model.canPost) OwnStatus(p.status, onStatus) else p.status?.let { Small("💬 $it") }
            p.music?.let { ProfileSong(it, p.musicPage, p.musicCover) }
            if (p.followsMe) {
                Text(
                    stringResource(R.string.follows_you), fontSize = 11.sp, fontWeight = FontWeight.Bold, color = secondary,
                    modifier = Modifier.background(MaterialTheme.colorScheme.surfaceContainerHighest, CircleShape).padding(horizontal = 6.dp, vertical = 2.dp),
                )
            }
            if (p.username.isNotEmpty() && p.username != p.name) Small("@" + p.username)
            if (p.nip05.isNotEmpty()) Nip05Label(p.nip05, p.nip05State, prominent = true)
            NpubChip(p.npub)
            Buttons(model, p, busy, onFollow, onStats, onEdit, onPushSettings)
            BadgeRow(badges, onBadge, choose = onChooseBadges.takeIf { p.isMe && model.canPost })
            if (p.aboutSegments.isNotEmpty()) About(model, p)
            Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                p.following?.let { CountLink(pluralStringResource(R.plurals.following_count, it.toInt(), it.toInt()), onFollows) }
                CountLink(stringResource(R.string.followers), onFollowers)
                if (relayCount != null && relayCount > 0) RelayCountLink(relayCount, onRelays)
            }
            Fields(p, onBirthday)
            error?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
        }
        HorizontalDivider(thickness = 0.5.dp)
    }
    viewer?.let { url -> FullImage(url) { viewer = null } }
}

@Composable
private fun Small(text: String) {
    Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
}

/** Our status, or a faint invitation to write one; tap opens the edit sheet. */
@Composable
private fun OwnStatus(status: String?, onClick: () -> Unit) {
    val color = MaterialTheme.colorScheme.onSurfaceVariant
    Text(
        "💬 " + (status ?: stringResource(R.string.status_write)),
        Modifier.clickable(onClickLabel = stringResource(R.string.status_edit), role = Role.Button, onClick = onClick).padding(vertical = 6.dp),
        style = MaterialTheme.typography.bodySmall, color = if (status == null) color.copy(alpha = 0.6f) else color, maxLines = 2, overflow = TextOverflow.Ellipsis,
    )
}

/**
 * The song on a profile (NIP-38), with its cover in the place of ♪ when there is one (iOS ProfileSong).
 * The place is taken before the cover is there. A tap opens the page of the song, if known.
 */
@Composable
private fun ProfileSong(song: String, page: String?, cover: String?) {
    val uri = LocalUriHandler.current
    val label = stringResource(R.string.profile_song, song)
    val opens = if (page == null) Modifier else Modifier
        .clickable(onClickLabel = stringResource(R.string.profile_song_open), role = Role.Button) { runCatching { uri.openUri(page) } }.padding(vertical = 6.dp)
    Row(
        opens.semantics(mergeDescendants = true) { contentDescription = label },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (cover == null) return@Row Small("♪ $song")
        RemoteImage(cover, 32.dp, RoundedCornerShape(5.dp)) {
            Box(Modifier.size(32.dp).background(MaterialTheme.colorScheme.surfaceContainerHighest), contentAlignment = Alignment.Center) {
                Icon(Ph.MusicNote, null, Modifier.size(16.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Small(song)
    }
}

/** npub1abc…xyz; tap copies (with a short "Copied"). */
@Composable
private fun NpubChip(npub: String) {
    val context = LocalContext.current
    var copied by remember { mutableStateOf(false) }
    LaunchedEffect(copied) { if (copied) { delay(1500); copied = false } }
    val tint = if (copied) Theme.ok(LocalDarkTheme.current) else MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        Modifier.background(MaterialTheme.colorScheme.surfaceContainerHighest, CircleShape).clickable { copyText(context, npub); copied = true }
            .padding(horizontal = 8.dp, vertical = 3.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Text(npub.take(12) + "…" + npub.takeLast(6), fontFamily = FontFamily.Monospace, fontSize = 12.sp, color = tint)
        Icon(if (copied) Ph.Check else Ph.Copy, stringResource(R.string.copy_npub), Modifier.size(12.dp), tint = tint)
        if (copied) Text(stringResource(R.string.copied_done), fontSize = 11.sp, color = tint)
    }
}

/** Yo!, ⚡ and Follow / 承認待ち / フォロー中, or statistics and ✏️ on our own profile. */
@Composable
private fun Buttons(model: AppModel, p: Profile, busy: Boolean, onFollow: () -> Unit, onStats: () -> Unit, onEdit: () -> Unit, onPushSettings: () -> Unit) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
        if (!p.isMe && model.canPost) YoButton(p.pubkey, "Yo!")
        // zap the person (not a note); only when they have a lightning address
        if (!p.isMe && p.zappable && model.canPost) {
            FilledTonalButton(onClick = { model.zapTarget = ZapTarget(p.pubkey, null, p.name) }) {
                Icon(Ph.LightningFill, "Zap", Modifier.size(18.dp), tint = Theme.zap(LocalDarkTheme.current))
            }
        }
        if (p.isMe && model.npub != null) {
            FilledTonalButton(onClick = onStats) { Icon(Ph.ChartBar, stringResource(R.string.stats_title), Modifier.size(18.dp)) }
        }
        if (p.isMe && model.canPost) {
            FilledTonalButton(onClick = onEdit) { Icon(Ph.PencilSimple, stringResource(R.string.edit_profile), Modifier.size(18.dp)) }
        }
        if (!p.isMe && model.npub != null) {
            model.push?.let { AuthorPushBell(it, p.pubkey, onPushSettings) }
            val label = stringResource(if (busy && model.engine.signerKind() == "remote") R.string.awaiting_approval else if (p.followedByMe) R.string.following else R.string.follow)
            if (p.followedByMe) {
                FilledTonalButton(onClick = onFollow, enabled = !busy && model.canPost) { Text(label, fontWeight = FontWeight.Bold) }
            } else {
                Button(onClick = onFollow, enabled = !busy && model.canPost) { Text(label, fontWeight = FontWeight.Bold) }
            }
        }
    }
}

/** The whole about text; a long one folds at 10 lines with 続きを読む. */
@Composable
private fun About(model: AppModel, p: Profile) {
    var expanded by remember(p.pubkey) { mutableStateOf(false) }
    val long = p.about.length > 280 || p.about.count { it == '\n' } > 10
    Box(Modifier.animateContentSize()) {
        InlineText(p.aboutSegments, model.settings.bodySize - 1f, MaterialTheme.colorScheme.onSurface, MaterialTheme.colorScheme.primary, maxLines = if (long && !expanded) 10 else Int.MAX_VALUE)
    }
    if (long) {
        TextButton(onClick = { expanded = !expanded }, contentPadding = ButtonDefaults.TextButtonContentPadding) {
            Text(stringResource(if (expanded) R.string.close else R.string.read_more), fontWeight = FontWeight.Bold)
        }
    }
}

@Composable
private fun CountLink(title: String, onClick: () -> Unit) {
    Row(Modifier.clickable(onClick = onClick).padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(title, style = MaterialTheme.typography.bodySmall)
        Icon(Ph.CaretRight, null, Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** 📡 and the number of their relays (iOS ProfileView: antenna and count). */
@Composable
private fun RelayCountLink(count: Int, onClick: () -> Unit) {
    val label = pluralStringResource(R.plurals.relays_count, count, count)
    Row(
        Modifier.clickable(onClick = onClick).padding(vertical = 6.dp).semantics(mergeDescendants = true) { contentDescription = label },
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Icon(Ph.Broadcast, null, Modifier.size(14.dp))
        Text("$count", style = MaterialTheme.typography.bodySmall)
        Icon(Ph.CaretRight, null, Modifier.size(14.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** Website, lightning, birthday and every other kind 0 field, selectable. */
@Composable
private fun Fields(p: Profile, onBirthday: () -> Unit) {
    val uri = LocalUriHandler.current
    val style = MaterialTheme.typography.bodySmall
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    SelectionContainer {
        Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
            if (p.website.isNotEmpty()) {
                val url = if (p.website.startsWith("http")) p.website else "https://" + p.website
                FieldRow(Ph.Link) { Text(p.website, style = style, color = MaterialTheme.colorScheme.primary, modifier = Modifier.clickable { runCatching { uri.openUri(url) } }) }
            }
            if (p.lud16.isNotEmpty()) FieldRow(Ph.Lightning) { Text(p.lud16, style = style) }
            p.birthday?.let { b ->
                FieldRow(Ph.Cake) {
                    Text(
                        if (p.birthdayToday) stringResource(R.string.birthday_today, b) else b, style = style,
                        modifier = if (p.birthdayToday) Modifier.clickable(onClick = onBirthday) else Modifier,
                    )
                }
            }
            p.extra.forEach { f ->
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(f.key, style = style, color = secondary, maxLines = 1)
                    Text(f.value, style = style, maxLines = 3, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
}

@Composable
private fun FieldRow(icon: androidx.compose.ui.graphics.vector.ImageVector, value: @Composable () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        Icon(icon, null, Modifier.width(16.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        value()
    }
}

/** Icon / banner full screen; tap closes. */
@Composable
private fun FullImage(url: String, close: () -> Unit) {
    androidx.compose.ui.window.Dialog(onDismissRequest = close, properties = androidx.compose.ui.window.DialogProperties(usePlatformDefaultWidth = false)) {
        Box(Modifier.fillMaxSize().background(Color.Black).clickable(onClick = close), contentAlignment = Alignment.Center) {
            OpenedImage(url, shown = true, Modifier.fillMaxSize())
            ViewerBar(MediaItem(url, video = false), close, Modifier.align(Alignment.TopCenter).safeDrawingPadding())
        }
    }
}
