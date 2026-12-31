package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import coil3.compose.AsyncImagePainter
import coil3.request.ImageRequest
import uniffi.nosnya_core.ProfileBadge

/** side of a badge in the profile row */
val BADGE_ROW_SIZE = 36.dp

/**
 * Badges (NIP-58) someone chose to show, in one row that scrolls sideways (iOS BadgeRow).
 * Entries still being looked for hold their place, so nothing moves when they arrive.
 * `choose`: on our own profile, opens the screen for choosing them.
 */
@Composable
fun BadgeRow(badges: List<ProfileBadge>, open: (ProfileBadge) -> Unit, choose: (() -> Unit)? = null) {
    if (badges.isEmpty() && choose == null) return
    LazyRow(
        Modifier.bleed(16.dp).fillMaxWidth().height(48.dp),
        contentPadding = PaddingValues(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        items(badges, key = { it.id }) { b ->
            if (b.ready) {
                val label = stringResource(R.string.badge_named, b.name)
                Box(
                    Modifier.size(BADGE_ROW_SIZE + 8.dp, 48.dp).clickable(role = Role.Button) { open(b) }.semantics { contentDescription = label },
                    contentAlignment = Alignment.Center,
                ) { BadgePicture(listOf(b.thumb, b.image), BADGE_ROW_SIZE) }
            } else {
                Box(Modifier.size(BADGE_ROW_SIZE + 8.dp, 48.dp).clearAndSetSemantics {}, contentAlignment = Alignment.Center) { BadgeBlank(BADGE_ROW_SIZE) }
            }
        }
        if (choose != null) item(key = "choose") {
            Box(Modifier.size(BADGE_ROW_SIZE + 8.dp, 48.dp).clickable(role = Role.Button, onClick = choose), contentAlignment = Alignment.Center) {
                Box(Modifier.size(BADGE_ROW_SIZE).dashedOutline(MaterialTheme.colorScheme.outline, BADGE_ROW_SIZE / 2), contentAlignment = Alignment.Center) {
                    Icon(Ph.Medal, stringResource(R.string.badges_choose), Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
    }
}

/** Wider than the padded column it is in by `by` on each side: scrolls to the screen edges. */
private fun Modifier.bleed(by: Dp) = layout { measurable, constraints ->
    val extra = by.roundToPx() * 2
    val placeable = measurable.measure(constraints.copy(minWidth = constraints.minWidth + extra, maxWidth = constraints.maxWidth + extra))
    layout(placeable.width - extra, placeable.height) { placeable.place(-extra / 2, 0) }
}

/** A dashed line around a place where something can be added. */
fun Modifier.dashedOutline(color: Color, radius: Dp) = drawBehind {
    val w = 1.dp.toPx()
    drawRoundRect(
        color, Offset(w / 2, w / 2), Size(size.width - w, size.height - w), CornerRadius(radius.toPx()),
        style = Stroke(w, pathEffect = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 3.dp.toPx()))),
    )
}

@Composable
private fun BadgeBlank(size: Dp, content: @Composable () -> Unit = {}) {
    Box(
        Modifier.size(size).background(MaterialTheme.colorScheme.surfaceContainerHighest, RoundedCornerShape(size / 5)),
        contentAlignment = Alignment.Center,
    ) { content() }
}

/**
 * A badge's picture, whole and with its transparent parts (iOS BadgePicture). The first
 * address that works is used; a quiet medal stands in when none does.
 * `animated`: plays an animated picture (rows and grids show stills).
 */
@Composable
fun BadgePicture(urls: List<String?>, size: Dp, modifier: Modifier = Modifier, animated: Boolean = false) {
    val list = remember(urls) { urls.filterNotNull().filter { it.isNotEmpty() }.distinct() }
    var at by remember(list) { mutableIntStateOf(0) }
    var loaded by remember(list) { mutableStateOf(false) }
    Box(modifier.size(size), contentAlignment = Alignment.Center) {
        if (!loaded) {
            BadgeBlank(size) {
                if (at >= list.size) Icon(Ph.Medal, null, Modifier.size(size * 0.5f), tint = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        list.getOrNull(at)?.let { url ->
            val context = LocalContext.current
            AsyncImage(
                model = remember(url, animated) { ImageRequest.Builder(context).data(url).still(!animated).impatient().build() },
                contentDescription = null,
                contentScale = ContentScale.Fit,
                modifier = Modifier.size(size),
                onState = {
                    loaded = it is AsyncImagePainter.State.Success
                    if (it is AsyncImagePainter.State.Error) at += 1
                },
            )
        }
    }
}

/** One badge: large picture, name, description and who gave it (iOS BadgeSheet). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BadgeSheet(badge: ProfileBadge, openProfile: (String) -> Unit, onDismiss: () -> Unit) {
    // as tall as its content: at half height the end of a longer description sat under the system bar
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp).padding(bottom = 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            BadgePicture(listOf(badge.image, badge.thumb), 200.dp, animated = true)
            if (badge.name.isNotEmpty()) {
                Text(
                    badge.name, Modifier.semantics { heading() }, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold,
                    textAlign = TextAlign.Center, maxLines = 3, overflow = TextOverflow.Ellipsis,
                )
            }
            if (badge.description.isNotEmpty()) {
                SelectionContainer {
                    Text(badge.description, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center)
                }
            }
            Row(
                Modifier.clickable(role = Role.Button) { onDismiss(); openProfile(badge.issuer) }.padding(vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(stringResource(R.string.badge_issuer), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Avatar(badge.issuerPicture, badge.issuer, badge.issuerName, 24.dp, LocalDarkTheme.current)
                Text(
                    badge.issuerName, Modifier.weight(1f, fill = false), style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.primary, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}
