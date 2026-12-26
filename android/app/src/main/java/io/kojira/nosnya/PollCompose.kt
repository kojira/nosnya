package io.kojira.nosnya

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TimePicker
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import java.time.Instant
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val POLL_MIN_OPTIONS = 2
private const val POLL_MAX_OPTIONS = 10

/** One option row being written (stable key for adding and removing). */
private class PollDraftOption(val id: Long) {
    var label by mutableStateOf("")
}

/**
 * Creates a poll (NIP-88, kind 1068): a question (starting from the composer's text),
 * 2 to 10 options, single or multiple choice and an optional end (iOS PollComposeSheet).
 * `protection` is the composer's, where the question comes from too.
 * Asks before sending; `sent` runs once the poll went out.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PollComposeSheet(model: AppModel, initialQuestion: String, protection: ProtectedChoice, onDismiss: () -> Unit, sent: () -> Unit) {
    var question by rememberSaveable { mutableStateOf(initialQuestion.trim()) }
    var nextId by remember { mutableStateOf(2L) }
    val options = remember { mutableStateListOf(PollDraftOption(0), PollDraftOption(1)) }
    var multiple by rememberSaveable { mutableStateOf(false) }
    // seconds from now; 0 = no end
    var duration by rememberSaveable { mutableStateOf(0L) }
    // the end (epoch seconds) when `duration` is CUSTOM_END
    var customEnd by rememberSaveable { mutableStateOf((System.currentTimeMillis() / 1000 + 3600 + 299) / 300 * 300) }
    var pickingDate by remember { mutableStateOf(false) }
    var pickingTime by remember { mutableStateOf(false) }
    var picking by remember { mutableStateOf(false) }
    var confirming by remember { mutableStateOf(false) }
    var sending by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    val scope = rememberCoroutineScope()
    val durations = listOf(
        0L to stringResource(R.string.none), 3600L to stringResource(R.string.hour_1), 86400L to stringResource(R.string.day_1),
        3 * 86400L to stringResource(R.string.day_3), 7 * 86400L to stringResource(R.string.day_7),
        CUSTOM_END to stringResource(R.string.poll_ends_custom),
    )
    val endFormat = DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT).withLocale(appLocale)
    val customLabel = endFormat.format(Instant.ofEpochSecond(customEnd).atZone(ZoneId.systemDefault()))
    val endSeconds = when (duration) {
        0L -> null
        CUSTOM_END -> customEnd
        else -> System.currentTimeMillis() / 1000 + duration
    }
    val endText = endSeconds?.let {
        stringResource(R.string.poll_ends_at, endFormat.format(Instant.ofEpochSecond(it).atZone(ZoneId.systemDefault())))
    }
    val labels = options.map { it.label.trim() }
    val filled = labels.filter { it.isNotEmpty() }
    val endOk = duration != CUSTOM_END || customEnd > System.currentTimeMillis() / 1000 + 60
    val ready = question.isNotBlank() && filled.size == labels.size && labels.toSet().size == labels.size && endOk

    fun create() {
        if (!ready || sending) return
        sending = true
        error = null
        val q = question
        val l = labels
        val m = multiple
        val protected = protection.on
        val endsAt = when (duration) {
            0L -> null
            CUSTOM_END -> customEnd.toULong()
            else -> (System.currentTimeMillis() / 1000 + duration).toULong()
        }
        scope.launch {
            val result = withContext(Dispatchers.IO) { runCatching { model.engine.createPoll(q, l, m, endsAt, protected) } }
            sending = false
            result.onSuccess { sent(); onDismiss() }.onFailure { error = coreMessage(it) }
        }
    }

    ModalBottomSheet(onDismissRequest = { if (!sending) onDismiss() }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = onDismiss, enabled = !sending) { Text(stringResource(R.string.cancel)) }
                Text(stringResource(R.string.poll_create), Modifier.weight(1f), fontWeight = FontWeight.Bold, textAlign = TextAlign.Center)
                if (sending) {
                    CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
                } else {
                    Button(onClick = { confirming = true }, enabled = ready) {
                        Icon(Ph.ChartBarHorizontal, null, Modifier.size(18.dp))
                        Text(stringResource(R.string.poll_create), Modifier.padding(start = 6.dp))
                    }
                }
            }
            Text(stringResource(R.string.poll_question), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            OutlinedTextField(
                question, { question = it }, Modifier.fillMaxWidth(), enabled = !sending, maxLines = 5,
                placeholder = { Text(stringResource(R.string.poll_question)) },
            )
            Text(stringResource(R.string.poll_options), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            options.forEachIndexed { index, option ->
                val n = index + 1
                Row(verticalAlignment = Alignment.CenterVertically) {
                    OutlinedTextField(
                        option.label, { option.label = it }, Modifier.weight(1f), enabled = !sending, singleLine = true,
                        placeholder = { Text(stringResource(R.string.poll_option_n, n)) },
                    )
                    if (options.size > POLL_MIN_OPTIONS) {
                        IconButton(onClick = { options.remove(option) }, enabled = !sending) {
                            Icon(Ph.MinusCircle, stringResource(R.string.poll_option_remove, n), tint = MaterialTheme.colorScheme.error)
                        }
                    }
                }
            }
            if (options.size < POLL_MAX_OPTIONS) {
                TextButton(onClick = { options.add(PollDraftOption(nextId)); nextId += 1 }, enabled = !sending) {
                    Icon(Ph.PlusCircle, null, Modifier.size(20.dp))
                    Text(stringResource(R.string.poll_option_add), Modifier.padding(start = 6.dp))
                }
            }
            if (filled.toSet().size < filled.size) {
                Text(stringResource(R.string.poll_option_duplicate), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            }
            Row(
                Modifier.fillMaxWidth().clickable(enabled = !sending) { multiple = !multiple }.padding(vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(Ph.ListChecks, null, Modifier.size(20.dp), tint = MaterialTheme.colorScheme.primary)
                Text(stringResource(R.string.poll_multiple), Modifier.weight(1f).padding(start = 10.dp))
                Switch(multiple, { multiple = it }, enabled = !sending)
            }
            Row(
                Modifier.fillMaxWidth().clickable(enabled = !sending) { picking = true }.padding(vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(Ph.Clock, null, Modifier.size(20.dp), tint = MaterialTheme.colorScheme.primary)
                Text(stringResource(R.string.poll_ends), Modifier.weight(1f).padding(start = 10.dp))
                Box {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(if (duration == CUSTOM_END) customLabel else durations.first { it.first == duration }.second, color = MaterialTheme.colorScheme.primary)
                        Icon(Ph.CaretDown, null, Modifier.size(16.dp).padding(start = 4.dp), tint = MaterialTheme.colorScheme.primary)
                    }
                    DropdownMenu(picking, { picking = false }) {
                        durations.forEach { (seconds, label) ->
                            DropdownMenuItem(
                                text = { Text(label) }, onClick = {
                                    picking = false
                                    if (seconds == CUSTOM_END) pickingDate = true else duration = seconds
                                },
                                trailingIcon = if (seconds == duration) ({ Icon(Ph.Check, null, Modifier.size(18.dp)) }) else null,
                            )
                        }
                    }
                }
            }
            if (!endOk) Text(stringResource(R.string.poll_ends_past), color = MaterialTheme.colorScheme.error)
            ProtectedChip(protection.on, enabled = !sending) { protection.on = false }
            error?.let { Text(CoreText.localize(it), color = MaterialTheme.colorScheme.error) }
        }
    }
    if (pickingDate) {
        val zone = ZoneId.systemDefault()
        val start = Instant.ofEpochSecond(customEnd).atZone(zone)
        val dateState = rememberDatePickerState(
            initialSelectedDateMillis = start.toLocalDate().atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli(),
        )
        DatePickerDialog(
            onDismissRequest = { pickingDate = false },
            confirmButton = {
                TextButton(onClick = {
                    dateState.selectedDateMillis?.let { ms ->
                        val day = Instant.ofEpochMilli(ms).atZone(ZoneOffset.UTC).toLocalDate()
                        customEnd = LocalDateTime.of(day, start.toLocalTime()).atZone(zone).toEpochSecond()
                    }
                    pickingDate = false
                    pickingTime = true
                }) { Text(stringResource(R.string.next)) }
            },
            dismissButton = { TextButton(onClick = { pickingDate = false }) { Text(stringResource(R.string.cancel)) } },
        ) { DatePicker(dateState) }
    }
    if (pickingTime) {
        val zone = ZoneId.systemDefault()
        val start = Instant.ofEpochSecond(customEnd).atZone(zone)
        val timeState = rememberTimePickerState(start.hour, start.minute)
        AlertDialog(
            onDismissRequest = { pickingTime = false },
            confirmButton = {
                TextButton(onClick = {
                    customEnd = LocalDateTime.of(start.toLocalDate(), LocalTime.of(timeState.hour, timeState.minute))
                        .atZone(zone).toEpochSecond()
                    duration = CUSTOM_END
                    pickingTime = false
                }) { Text(stringResource(R.string.ok)) }
            },
            dismissButton = { TextButton(onClick = { pickingTime = false }) { Text(stringResource(R.string.cancel)) } },
            text = { TimePicker(timeState) },
        )
    }
    if (confirming) {
        AlertDialog(
            onDismissRequest = { confirming = false },
            title = { Text(stringResource(R.string.poll_create_confirm)) },
            text = { Text(listOfNotNull(question.trim(), endText).joinToString("\n")) },
            confirmButton = { TextButton(onClick = { confirming = false; create() }) { Text(stringResource(R.string.poll_create)) } },
            dismissButton = { TextButton(onClick = { confirming = false }) { Text(stringResource(R.string.cancel)) } },
        )
    }
}

/** `duration` value for an end date and time picked by hand */
private const val CUSTOM_END = -1L
