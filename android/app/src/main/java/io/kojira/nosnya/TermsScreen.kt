package io.kojira.nosnya

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

/** The terms version; agreeing is asked again when it goes up (iOS Terms.version). */
const val TERMS_VERSION = 2

/** the terms with their URLs tappable (iOS Terms.linked) */
@Composable
private fun termsText(): AnnotatedString {
    val text = stringResource(R.string.terms_body)
    val color = MaterialTheme.colorScheme.primary
    return remember(text, color) {
        buildAnnotatedString {
            append(text)
            Regex("https://[!-~]+").findAll(text).forEach {
                addLink(LinkAnnotation.Url(it.value, TextLinkStyles(SpanStyle(color = color))), it.range.first, it.range.last + 1)
            }
        }
    }
}

/** 利用規約とプライバシー from the settings (iOS TermsView). */
@Composable
fun TermsScreen(onBack: () -> Unit) {
    Scaffold(topBar = { BackTopBar(stringResource(R.string.terms_privacy), onBack) }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).verticalScroll(rememberScrollState()).padding(16.dp)) {
            Text(termsText(), style = MaterialTheme.typography.bodyMedium)
            Text(stringResource(R.string.icons_credit), Modifier.padding(top = 24.dp), style = MaterialTheme.typography.labelLarge)
            Text(stringResource(R.string.phosphor_license), Modifier.padding(top = 4.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

/**
 * First launch (and after the terms change): the terms over everything until agreed
 * (iOS TermsGate). Back leaves the app as usual.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TermsGate(settings: Settings, content: @Composable () -> Unit) {
    if (settings.termsAccepted >= TERMS_VERSION) {
        content()
        return
    }
    Scaffold(topBar = { CenterAlignedTopAppBar(title = { Text(stringResource(R.string.terms_title)) }) }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner)) {
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(16.dp)) {
                Text(termsText(), style = MaterialTheme.typography.bodyMedium)
            }
            Button(onClick = { settings.termsAccepted = TERMS_VERSION }, Modifier.fillMaxWidth().padding(16.dp)) {
                Text(stringResource(R.string.agree_and_start), fontWeight = FontWeight.Bold, modifier = Modifier.padding(vertical = 6.dp))
            }
        }
    }
}
