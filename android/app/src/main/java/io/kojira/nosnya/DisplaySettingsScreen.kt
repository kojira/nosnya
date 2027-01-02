package io.kojira.nosnya

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.sp
import uniffi.nosnya_core.Message42
import uniffi.nosnya_core.Segment

/** Settings → 表示 (iOS DisplaySettingsView). */
@Composable
fun DisplaySettingsScreen(model: AppModel, onBack: () -> Unit) {
    val s = model.settings
    Scaffold(topBar = { BackTopBar(stringResource(R.string.display), onBack) }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).verticalScroll(rememberScrollState())) {
            FormSection {
                MenuPickerRow(stringResource(R.string.appearance), listOf(
                    "system" to stringResource(R.string.follow_system), "light" to stringResource(R.string.light), "dark" to stringResource(R.string.dark),
                ), s.appearance) { s.appearance = it }
            }
            FontSizeSection(s)
            FormSection {
                MenuPickerRow(stringResource(R.string.language), listOf(
                    "system" to stringResource(R.string.follow_system), "ja" to "日本語", "en" to "English",
                ), s.language) { s.language = it }
            }
            FormSection(header = stringResource(R.string.preview)) { TextSizePreview(s) }
            FormSection(header = stringResource(R.string.timeline_order), footer = stringResource(R.string.timeline_order_footer)) {
                ChoiceRows(listOf(false to stringResource(R.string.newest_bottom), true to stringResource(R.string.newest_top)), s.feedNewestFirst) { s.feedNewestFirst = it }
            }
            val styles = listOf(false to stringResource(R.string.style_posts), true to stringResource(R.string.style_bubbles))
            FormSection(header = stringResource(R.string.timeline_style)) {
                ChoiceRows(styles, s.timelineBubbles) { s.timelineBubbles = it }
            }
            FormSection(header = stringResource(R.string.channel_style), footer = stringResource(R.string.channel_style_footer)) {
                ChoiceRows(styles, s.chatBubbles) { s.chatBubbles = it }
            }
            FormSection(header = stringResource(R.string.reselect_header), footer = stringResource(R.string.reselect_footer)) {
                ChoiceRows(listOf(0 to stringResource(R.string.reselect_latest), 1 to stringResource(R.string.reselect_travel)), s.tabReselect) { s.tabReselect = it }
                if (s.tabReselect == 1) {
                    MenuPickerRow(stringResource(R.string.travel_step), listOf(
                        15 to stringResource(R.string.min_15), 60 to stringResource(R.string.hour_1), 180 to stringResource(R.string.hour_3),
                        360 to stringResource(R.string.hour_6), 720 to stringResource(R.string.hour_12), 1440 to stringResource(R.string.day_1),
                    ), s.timeTravelMinutes) { s.timeTravelMinutes = it }
                }
            }
            FormSection(header = stringResource(R.string.compose_header), footer = stringResource(R.string.compose_footer)) {
                ChoiceRows(listOf(true to stringResource(R.string.compose_inline), false to stringResource(R.string.compose_button)), s.chatComposer) { s.chatComposer = it }
            }
            FormSection(footer = stringResource(R.string.protect_post_about)) {
                ToggleRow(stringResource(R.string.always_protect), s.alwaysProtect) { s.alwaysProtect = it }
            }
            FormSection(header = stringResource(R.string.channel_style), footer = stringResource(R.string.adult_footer)) {
                ToggleRow(stringResource(R.string.show_adult_channels), s.showAdultChannels) { s.showAdultChannels = it }
            }
            FormSection(header = stringResource(R.string.app_icon)) { AppIconPicker() }
            FormSection(header = stringResource(R.string.reaction_header), footer = stringResource(R.string.reaction_footer)) {
                DefaultReactionRow(s)
            }
            FormSection(header = stringResource(R.string.post_display), footer = stringResource(R.string.post_display_footer)) {
                ToggleRow(stringResource(R.string.show_link_previews), s.linkPreviews) { s.linkPreviews = it; model.engine.setLinkPreviews(it) }
                ToggleRow(stringResource(R.string.show_feed_reactions), s.feedReactions) { s.feedReactions = it; model.engine.setFeedReactions(it) }
                ToggleRow(stringResource(R.string.show_feed_statuses), s.feedStatuses) { s.feedStatuses = it; model.engine.setFeedStatuses(it) }
                ToggleRow(stringResource(R.string.show_via), s.showVia) { s.showVia = it }
                ToggleRow(stringResource(R.string.send_via), s.sendVia) { s.sendVia = it; model.engine.setSendClientTag(it) }
                ToggleRow(stringResource(R.string.show_cw_posts), s.showContentWarnings) { s.showContentWarnings = it }
            }
            FormSection(header = stringResource(R.string.time_display)) {
                ChoiceRows(listOf(false to stringResource(R.string.time_absolute), true to stringResource(R.string.time_relative)), s.relativeTime) { s.relativeTime = it }
                ToggleRow(stringResource(R.string.show_seconds), s.showSeconds) { s.showSeconds = it }
                ToggleRow(stringResource(R.string.use_24h), s.use24h) { s.use24h = it }
            }
        }
    }
}

@Composable
private fun FontSizeSection(s: Settings) {
    val labels = listOf(R.string.size_small, R.string.size_smaller, R.string.size_standard, R.string.size_large, R.string.size_xlarge)
    FormSection(header = stringResource(R.string.text_size)) {
        Slider(s.fontStep.toFloat(), { s.fontStep = Math.round(it) }, valueRange = 0f..4f, steps = 3)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            labels.forEachIndexed { i, l ->
                Text(stringResource(l), fontSize = 12.sp, color = if (i == s.fontStep) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        ToggleRow(stringResource(R.string.follow_system_font), s.followSystemFont) { s.followSystemFont = it }
    }
}

/** A sample chat message at the chosen size (iOS: a MessageRow with a made-up message). */
@Composable
private fun TextSizePreview(s: Settings) {
    val text = stringResource(R.string.text_size_preview)
    val m = remember(text) {
        Message42(
            id = "p", pubkey = "preview", author = "jack", picture = null, createdAt = (System.currentTimeMillis() / 1000).toULong(),
            content = text, segments = listOf(Segment.Text(text)), replyTo = null, replyPreview = null, reactions = emptyList(),
            client = "nosnya", mine = false, zappable = false, contentWarning = null,
        )
    }
    MessageRow(m, showHeader = true, settings = s, onReply = {}, onChooseRecipients = {}, onQuote = {})
}
