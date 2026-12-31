package io.kojira.nosnya

import android.content.ClipData
import android.content.ContentResolver
import android.net.Uri
import android.os.Bundle
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputConnectionWrapper
import android.view.inputmethod.InputContentInfo
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.platform.ClipboardManager
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.PlatformTextInputInterceptor
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import androidx.compose.ui.text.AnnotatedString
import kotlinx.coroutines.launch

/**
 * The text field in `field` also takes pictures, into `tray`: from the clipboard with its own
 * Paste, and from the keyboard (its clipboard, GIFs, stickers). The field stays the one that
 * holds a TextFieldValue: Modifier.contentReceiver works only with the TextFieldState one, and
 * moving to that would replace how the cursor, suggestions and conversion are handled.
 */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
fun TakesPastedImages(model: AppModel, tray: AttachmentTray, field: @Composable () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val system = LocalClipboardManager.current
    val clipboard = remember(model, tray, context, system) {
        ImageClipboard(system, canAttach = { model.canPost && tray.canAdd }) { uris, declared ->
            scope.launch { tray.addPasted(uris, declared, context) }
        }
    }
    val keyboard = remember(model, tray, context) {
        PlatformTextInputInterceptor { request, next ->
            next.startInputMethod(PlatformTextInputMethodRequest { info ->
                val connection = request.createInputConnection(info)
                if (!model.canPost) return@PlatformTextInputMethodRequest connection
                info.contentMimeTypes = arrayOf("image/*")
                ImageInputConnection(connection) { content ->
                    if (!model.canPost || !tray.canAdd) return@ImageInputConnection false
                    val types = content.description.let { d -> List(d.mimeTypeCount, d::getMimeType) }
                    if (types.none(PastedImages::isImage) || content.contentUri.scheme != ContentResolver.SCHEME_CONTENT) return@ImageInputConnection false
                    content.requestPermission()
                    scope.launch { tray.addPasted(listOf(content.contentUri), types, context) { content.releasePermission() } }
                    true
                }
            })
        }
    }
    CompositionLocalProvider(LocalClipboardManager provides clipboard) { InterceptPlatformTextInput(keyboard, field) }
}

/**
 * The system clipboard for a field that takes pictures. The field asks [hasText] to offer
 * Paste (only the clip's description is looked at) and calls [getText] when the user
 * pastes: only then is the clip read.
 */
private class ImageClipboard(
    private val system: ClipboardManager, private val canAttach: () -> Boolean, private val attach: (List<Uri>, List<String>) -> Unit,
) : ClipboardManager by system {
    private fun offersImage() = system.nativeClipboard.primaryClipDescription?.hasMimeType("image/*") == true && canAttach()

    override fun hasText(): Boolean = system.hasText() || offersImage()

    override fun getText(): AnnotatedString? {
        val clip = (if (offersImage()) system.nativeClipboard.primaryClip else null) ?: return system.getText()
        val items = List(clip.itemCount, clip::getItemAt)
        // other apps' content only: a file path could name one of our own files
        val uris = items.mapNotNull(ClipData.Item::getUri).filter { it.scheme == ContentResolver.SCHEME_CONTENT }
        if (uris.isEmpty() || !PastedImages.winOver(items.mapNotNull { it.text?.toString() })) return system.getText()
        attach(uris, clip.description.let { d -> List(d.mimeTypeCount, d::getMimeType) })
        return null
    }
}

/** The field's connection to the keyboard; `take` gets a picture the keyboard inserts and says whether it was taken. */
private class ImageInputConnection(target: InputConnection, private val take: (InputContentInfo) -> Boolean) : InputConnectionWrapper(target, false) {
    override fun commitContent(content: InputContentInfo, flags: Int, opts: Bundle?): Boolean = take(content)
}
