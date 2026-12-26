package io.kojira.nosnya

import android.view.inputmethod.EditorInfo
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType

/**
 * Around every field that takes a secret (keys, passwords, connection addresses): asks the
 * keyboard not to learn what is typed. Use with [secretKeyboard], also where the text is shown.
 */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
fun SecretInput(field: @Composable () -> Unit) {
    InterceptPlatformTextInput(
        interceptor = { request, next ->
            next.startInputMethod(PlatformTextInputMethodRequest { info ->
                request.createInputConnection(info).also { info.imeOptions = info.imeOptions or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING }
            })
        },
        content = field,
    )
}

fun secretKeyboard(action: ImeAction = ImeAction.Unspecified) =
    KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Password, imeAction = action)
