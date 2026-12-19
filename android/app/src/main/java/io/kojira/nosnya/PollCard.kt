package io.kojira.nosnya

import android.icu.text.MeasureFormat
import android.icu.util.Measure
import android.icu.util.MeasureUnit
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Undo
import androidx.compose.material.icons.filled.CheckBox
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.CheckBoxOutlineBlank
import androidx.compose.material.icons.outlined.Checklist
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.People
import androidx.compose.material.icons.outlined.Schedule
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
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
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch
import uniffi.nosnya_core.Poll
import uniffi.nosnya_core.PollOption
import uniffi.nosnya_core.PollVoter
import java.util.Locale
import kotlin.math.roundToInt

/**
 * A poll (NIP-88, kind 1068) under its question: option buttons until we vote
 * or it ends, then bars with each option's share and count (iOS PollCard).
 */
@Composable
fun PollCard(id: String, settings: Settings, modifier: Modifier = Modifier) {
    val model = LocalAppModel.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var poll by remember(id) { mutableStateOf(model.engine.poll(id)) }
    // multiplechoice: options ticked before "vote"
    var picked by remember(id) { mutableStateOf(setOf<String>()) }
    var sending by remember(id) { mutableStateOf(false) }
    // "choose again": options shown again, our previous choice ticked
    var revoting by remember(id) { mutableStateOf(false) }
    // option ids waiting for the "vote for …?" confirmation
    var confirming by remember(id) { mutableStateOf<List<String>?>(null) }
    // "who voted" sheet (iOS pollVotersTarget)
    var showVoters by remember(id) { mutableStateOf(false) }
    LaunchedEffect(id, model.tick) { model.read { it.poll(id) }?.let { if (it != poll) poll = it } }
    val p = poll ?: return
    val openVoters = { if (p.total > 0u) showVoters = true }

    fun vote(options: List<String>) {
        if (options.isEmpty() || sending) return
        sending = true
        scope.launch {
            runCatching { model.read { it.votePoll(id, options) } }
                .onSuccess { picked = emptySet(); revoting = false }
                .onFailure { Toast.makeText(context, coreMessage(it), Toast.LENGTH_SHORT).show() }
            sending = false
            model.read { it.poll(id) }?.let { poll = it }
        }
    }

    val showResults = !revoting && (p.ended || p.mine.isNotEmpty() || !model.canPost)
    Column(modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (showResults) {
            p.options.forEach { PollResult(it, p.total, settings, openVoters) }
        } else {
            p.options.forEach { o ->
                val on = o.id in picked
                PollChoice(o, p.multiple, on, enabled = !sending, settings) {
                    if (p.multiple) picked = if (on) picked - o.id else picked + o.id else confirming = listOf(o.id)
                }
            }
            if (p.multiple) PollVoteButton(empty = picked.isEmpty(), sending, settings) { confirming = p.options.map { it.id }.filter { it in picked } }
        }
        val canRevote = !p.ended && p.mine.isNotEmpty() && model.canPost
        val onRevote = if (canRevote) { { if (revoting) { revoting = false; picked = emptySet() } else { picked = p.mine.toSet(); revoting = true } } } else null
        PollFooter(p, revoting, onVoters = openVoters, onRevote = onRevote)
    }
    if (showVoters) PollVotersSheet(id, settings) { showVoters = false }
    confirming?.let { options ->
        val labels = p.options.filter { it.id in options }.joinToString("、") { it.label }
        AlertDialog(
            onDismissRequest = { confirming = null },
            title = { Text(stringResource(R.string.poll_confirm_title, labels)) },
            text = { Text(stringResource(R.string.poll_confirm_body)) },
            confirmButton = { TextButton(onClick = { confirming = null; vote(options) }) { Text(stringResource(R.string.poll_vote)) } },
            dismissButton = { TextButton(onClick = { confirming = null }) { Text(stringResource(R.string.cancel)) } },
        )
    }
}

private val pollShape = RoundedCornerShape(10.dp)

@Composable
private fun PollChoice(o: PollOption, multiple: Boolean, on: Boolean, enabled: Boolean, settings: Settings, onClick: () -> Unit) {
    val dark = LocalDarkTheme.current
    val accent = MaterialTheme.colorScheme.primary
    val hint = stringResource(if (multiple) R.string.poll_select else R.string.poll_vote_action)
    Row(
        Modifier.fillMaxWidth()
            .background(if (on) Theme.accentBg(dark) else MaterialTheme.colorScheme.surfaceContainerHigh, pollShape)
            .border(if (on) 1.5.dp else 0.5.dp, if (on) accent else MaterialTheme.colorScheme.outlineVariant, pollShape)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .semantics {
                contentDescription = o.label
                selected = on
                onClick(label = hint) { onClick(); true }
            }
            .padding(horizontal = 12.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (multiple) Icon(if (on) Icons.Filled.CheckBox else Icons.Outlined.CheckBoxOutlineBlank, null, Modifier.size(20.dp), tint = accent)
        Text(o.label, fontSize = (settings.bodySize - 1).sp, color = MaterialTheme.colorScheme.onSurface)
    }
}

@Composable
private fun PollVoteButton(empty: Boolean, sending: Boolean, settings: Settings, onClick: () -> Unit) {
    val label = stringResource(R.string.poll_vote_action)
    val fg = if (empty) MaterialTheme.colorScheme.onSurfaceVariant else Color.White
    Row(
        Modifier.background(if (empty) MaterialTheme.colorScheme.surfaceContainerHighest else MaterialTheme.colorScheme.primary, RoundedCornerShape(50))
            .clickable(enabled = !empty && !sending, role = Role.Button, onClick = onClick)
            .clearAndSetSemantics { contentDescription = label; onClick(label = label) { onClick(); true } }
            .padding(horizontal = 14.dp, vertical = 7.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        if (sending) CircularProgressIndicator(Modifier.size(14.dp), color = fg, strokeWidth = 2.dp)
        else Icon(Icons.Outlined.Check, null, Modifier.size(16.dp), tint = fg)
        Text(stringResource(R.string.poll_vote), fontSize = (settings.bodySize - 2).sp, fontWeight = FontWeight.SemiBold, color = fg)
    }
}

@Composable
private fun PollResult(o: PollOption, total: UInt, settings: Settings, onClick: () -> Unit) {
    val pct = if (total == 0u) 0 else (o.votes.toDouble() / total.toDouble() * 100).roundToInt()
    val accent = MaterialTheme.colorScheme.primary
    val description = pluralStringResource(R.plurals.poll_result, o.votes.toInt(), o.label, o.votes.toInt(), pct) + if (o.mine) stringResource(R.string.poll_your_vote) else ""
    val hint = stringResource(R.string.poll_voters_title)
    Box(
        Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainerHigh, pollShape)
            .clip(pollShape)
            .clickable(role = Role.Button, onClick = onClick)
            .clearAndSetSemantics { contentDescription = description; onClick(label = hint) { onClick(); true } },
    ) {
        Box(Modifier.matchParentSize(), contentAlignment = Alignment.CenterStart) {
            if (pct > 0) {
                Box(
                    Modifier.fillMaxWidth(pct / 100f).fillMaxHeight()
                        .background(if (o.mine) accent.copy(alpha = 0.32f) else MaterialTheme.colorScheme.surfaceContainerHighest, pollShape),
                )
            }
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 9.dp), verticalAlignment = Alignment.CenterVertically) {
            Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(o.label, fontSize = (settings.bodySize - 1).sp, fontWeight = if (o.mine) FontWeight.Bold else FontWeight.Normal, modifier = Modifier.weight(1f, fill = false))
                if (o.mine) Icon(Icons.Filled.CheckCircle, null, Modifier.size(14.dp), tint = accent)
            }
            Spacer(Modifier.width(4.dp))
            Text("$pct%", fontSize = (settings.bodySize - 2).sp, fontWeight = FontWeight.SemiBold)
        }
    }
}

@Composable
private fun PollFooter(p: Poll, revoting: Boolean, onVoters: () -> Unit, onRevote: (() -> Unit)?) {
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    Row(Modifier.fillMaxWidth().padding(top = 2.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        val voters = pluralStringResource(R.plurals.poll_voters, p.total.toInt(), p.total.toInt())
        val votersHint = stringResource(R.string.poll_voters_title)
        Row(
            Modifier.clickable(enabled = p.total > 0u, role = Role.Button, onClick = onVoters)
                .clearAndSetSemantics { contentDescription = voters; if (p.total > 0u) onClick(label = votersHint) { onVoters(); true } },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(Icons.Outlined.People, null, Modifier.size(14.dp), tint = secondary)
            Text(" ${p.total}", fontSize = 12.sp, color = secondary)
        }
        if (p.multiple) Icon(Icons.Outlined.Checklist, stringResource(R.string.poll_multiple), Modifier.size(14.dp), tint = secondary)
        p.endsAt?.let { end ->
            val left = remaining(end, LocalConfiguration.current.locales[0])
            val text = if (p.ended) stringResource(R.string.poll_ended) else stringResource(R.string.poll_time_left, left)
            val label = if (p.ended) stringResource(R.string.poll_ended_label) else stringResource(R.string.poll_time_left_label, left)
            Row(Modifier.clearAndSetSemantics { contentDescription = label }, verticalAlignment = Alignment.CenterVertically) {
                Icon(if (p.ended) Icons.Outlined.Lock else Icons.Outlined.Schedule, null, Modifier.size(14.dp), tint = secondary)
                Text(" $text", fontSize = 12.sp, color = secondary)
            }
        }
        onRevote?.let { revote ->
            Spacer(Modifier.weight(1f))
            Row(
                Modifier.clickable(role = Role.Button, onClick = revote).padding(vertical = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(if (revoting) Icons.Outlined.Close else Icons.AutoMirrored.Outlined.Undo, null, Modifier.size(14.dp), tint = MaterialTheme.colorScheme.primary)
                Text(" " + stringResource(if (revoting) R.string.poll_revote_stop else R.string.poll_revote), fontSize = 12.sp, color = MaterialTheme.colorScheme.primary)
            }
        }
    }
}

/** Time until [end] in its largest unit (days, hours or minutes; at least 1 minute), as iOS DateComponentsFormatter .short. */
private fun remaining(end: ULong, locale: Locale): String {
    val left = maxOf(60L, end.toLong() - System.currentTimeMillis() / 1000)
    val measure = when {
        left >= 86_400 -> Measure(left / 86_400, MeasureUnit.DAY)
        left >= 3_600 -> Measure(left / 3_600, MeasureUnit.HOUR)
        else -> Measure(left / 60, MeasureUnit.MINUTE)
    }
    return MeasureFormat.getInstance(locale, MeasureFormat.FormatWidth.SHORT).format(measure)
}

/**
 * Who voted for which option (iOS PollVotersView): a section per option with its
 * voters, newest first (counted responses only). Tapping a person opens their
 * profile, as in the "who reacted" sheet.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PollVotersSheet(id: String, settings: Settings, onDismiss: () -> Unit) {
    val model = LocalAppModel.current
    val actions = LocalRichTextActions.current
    val dark = LocalDarkTheme.current
    var poll by remember(id) { mutableStateOf(model.engine.poll(id)) }
    var voters by remember(id) { mutableStateOf(model.engine.pollVoters(id)) }
    LaunchedEffect(id, model.tick) {
        model.read { it.poll(id) }?.let { if (it != poll) poll = it }
        model.read { it.pollVoters(id) }.let { if (it != voters) voters = it }
    }
    val me = remember { model.engine.myPubkey() }
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Text(stringResource(R.string.poll_voters_title), Modifier.fillMaxWidth().padding(bottom = 8.dp), style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
        val p = poll
        if (p == null || voters.isEmpty()) {
            Box(Modifier.fillMaxWidth().padding(40.dp), contentAlignment = Alignment.Center) {
                Text(stringResource(R.string.poll_voters_none), color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            return@ModalBottomSheet
        }
        LazyColumn(Modifier.heightIn(max = 520.dp)) {
            p.options.forEach { o ->
                val people = voters.filter { o.id in it.optionIds }
                item(key = "o|" + o.id) { PollVotersHeader(o, people.size) }
                items(people, key = { o.id + "|" + it.pubkey }) { v ->
                    PollVoterRow(v, v.pubkey == me, settings, dark) { onDismiss(); actions.openProfile(v.pubkey) }
                }
            }
        }
    }
}

@Composable
private fun PollVotersHeader(o: PollOption, count: Int) {
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    val voters = pluralStringResource(R.plurals.poll_voters, count, count)
    Row(
        Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainerHigh).padding(horizontal = 16.dp, vertical = 6.dp).semantics { heading() },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(o.label, Modifier.weight(1f, fill = false), fontSize = 13.sp, fontWeight = FontWeight.SemiBold, color = secondary, maxLines = 2)
            if (o.mine) Icon(Icons.Filled.CheckCircle, stringResource(R.string.poll_your_vote), Modifier.size(14.dp), tint = MaterialTheme.colorScheme.primary)
        }
        Row(Modifier.clearAndSetSemantics { contentDescription = voters }, verticalAlignment = Alignment.CenterVertically) {
            Icon(Icons.Outlined.People, null, Modifier.size(14.dp), tint = secondary)
            Text(" $count", fontSize = 13.sp, color = secondary)
        }
    }
}

@Composable
private fun PollVoterRow(v: PollVoter, mine: Boolean, settings: Settings, dark: Boolean, onClick: () -> Unit) {
    val model = LocalAppModel.current
    val name = remember(v.pubkey, model.tick) { model.engine.authorName(v.pubkey) }
    val picture = remember(v.pubkey, model.tick) { model.engine.authorPicture(v.pubkey) }
    Row(
        Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Avatar(picture, v.pubkey, name, 32.dp, dark)
        Text(if (mine) stringResource(R.string.reactor_me, name) else name, Modifier.weight(1f), fontSize = 14.sp, fontWeight = FontWeight.Bold, maxLines = 1)
        Text(TimeFormat.absolute(v.createdAt, settings), fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}
