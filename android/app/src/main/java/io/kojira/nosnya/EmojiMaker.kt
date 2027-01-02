package io.kojira.nosnya

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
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
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage

/** Makes one emoji from a picture and a name (iOS EmojiMaker). */
@Composable
fun EmojiMakerPage(model: AppModel, page: EmojiScreen.Make) {
    val photos = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri -> uri?.let { page.take(it, named = false) } }
    val files = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri -> uri?.let { page.take(it, named = true) } }
    val busy = page.work.busy
    Scaffold(topBar = { BackTopBar(stringResource(R.string.emoji_make), model.emojiScreens::back) { SaveAction(busy, page.ready, page::save) } }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).imePadding().verticalScroll(rememberScrollState())) {
            EmojiWorkNotice(model, page.work)
            Column(Modifier.fillMaxWidth().padding(16.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(16.dp)) {
                PictureChoice(
                    page, { photos.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) }, { files.launch(EmojiPictures.MIMES) },
                )
                OutlinedTextField(
                    page.name, page::rename, Modifier.fillMaxWidth(), enabled = !busy, singleLine = true, label = { Text(stringResource(R.string.profile_name)) },
                    placeholder = { Text("neko_1") }, prefix = { Text(":") }, suffix = { Text(":") }, isError = page.problem != null,
                    supportingText = page.problem?.let { { Text(emojiMessage(it)) } },
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii),
                )
                IconLine(Ph.Globe, stringResource(R.string.emoji_make_public))
            }
        }
    }
}

@Composable
private fun PictureChoice(page: EmojiScreen.Make, pickPhoto: () -> Unit, pickFile: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    val label = stringResource(R.string.emoji_choose_picture)
    Box {
        Box(
            Modifier.size(140.dp).clickable(!page.work.busy && !page.reading, role = Role.Button) { open = true }.semantics { contentDescription = label },
            contentAlignment = Alignment.Center,
        ) {
            val file = page.file
            when {
                page.reading -> Waiting()
                file != null -> AsyncImage(file, null, Modifier.size(140.dp), contentScale = ContentScale.Fit)
                else -> Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surfaceContainerHighest, RoundedCornerShape(28.dp)), contentAlignment = Alignment.Center) {
                    Icon(Ph.Image, null, Modifier.size(40.dp), tint = MaterialTheme.colorScheme.primary)
                }
            }
        }
        DropdownMenu(open, { open = false }) {
            DropdownMenuItem({ Text(stringResource(R.string.badge_from_photo)) }, { open = false; pickPhoto() }, leadingIcon = { Icon(Ph.Image, null) })
            DropdownMenuItem({ Text(stringResource(R.string.emoji_from_file)) }, { open = false; pickFile() }, leadingIcon = { Icon(Ph.Folder, null) })
        }
    }
}

/** Makes a set and puts it on our list (iOS EmojiSetMaker). */
@Composable
fun EmojiSetMakerPage(model: AppModel, page: EmojiScreen.MakeSet) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { if (page.made == null) focus.requestFocus() }
    val busy = page.work.busy
    Scaffold(topBar = {
        BackTopBar(stringResource(R.string.emoji_set_make), model.emojiScreens::back) {
            if (busy) SaveAction(true, false) {}
            else TextButton(onClick = page::save, enabled = page.title.isNotBlank()) { Text(stringResource(if (page.made == null) R.string.create else R.string.emoji_set_use), fontWeight = FontWeight.Bold) }
        }
    }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).imePadding().verticalScroll(rememberScrollState())) {
            EmojiWorkNotice(model, page.work)
            Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                if (page.made != null) IconLine(Ph.Check, stringResource(R.string.emoji_set_made))
                OutlinedTextField(
                    page.title, { page.title = it }, Modifier.fillMaxWidth().focusRequester(focus), enabled = !busy && page.made == null, singleLine = true,
                    label = { Text(stringResource(R.string.emoji_set_name)) },
                )
                IconLine(Ph.Globe, stringResource(R.string.emoji_public))
            }
        }
    }
}
