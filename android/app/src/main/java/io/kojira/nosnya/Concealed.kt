package io.kojira.nosnya

import android.os.Build
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

/** Hides a picture until it is tapped: blurred, or covered on Android 11 and older, where `blur` does nothing. */
fun Modifier.concealed(hidden: Boolean): Modifier = when {
    !hidden -> this
    Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> blur(24.dp)
    else -> drawWithContent { drawRect(Color(0xFF55585F)) }
}
