package io.kojira.nosnya

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil3.compose.AsyncImage
import uniffi.nosnya_core.SocialPost
import java.text.DateFormat
import java.util.Date

/** A post on X shown like the post itself; X's page has no text and an empty picture (iOS XPostCard). */
@Composable
fun XPostCard(post: SocialPost, onOpen: () -> Unit) {
    val settings = LocalAppModel.current.settings
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Column(
        Modifier.widthIn(max = 340.dp).clip(RoundedCornerShape(14.dp))
            .background(MaterialTheme.colorScheme.surfaceContainer)
            .border(0.5.dp, MaterialTheme.colorScheme.outlineVariant, RoundedCornerShape(14.dp))
            .clickable(onClick = onOpen).padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Avatar(post.avatar, post.handle, post.name, 40.dp, LocalDarkTheme.current)
            Column(Modifier.weight(1f)) {
                Text(post.name, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold, maxLines = 1)
                val date = if (post.createdAt > 0u) " · " + DateFormat.getDateInstance(DateFormat.LONG, appLocale).format(Date(post.createdAt.toLong() * 1000)) else ""
                Text("@${post.handle}$date", style = MaterialTheme.typography.labelSmall, color = secondary, maxLines = 1)
            }
            Text("𝕏", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
        }
        if (post.text.isNotEmpty()) Text(post.text, fontSize = maxOf(13f, settings.bodySize - 1).sp, maxLines = 12)
        post.photo?.let { photo ->
            AsyncImage(photo, null, Modifier.fillMaxWidth().height(160.dp).clip(RoundedCornerShape(10.dp)), contentScale = ContentScale.Crop)
        }
        Text(stringResource(R.string.open_in_x), Modifier.fillMaxWidth(), style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.Bold, color = secondary, textAlign = TextAlign.End)
    }
}
