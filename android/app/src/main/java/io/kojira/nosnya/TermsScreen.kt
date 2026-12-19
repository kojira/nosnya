package io.kojira.nosnya

import android.content.Intent
import android.net.Uri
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
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

/** The terms version; agreeing is asked again when it goes up (iOS Terms.version). */
const val TERMS_VERSION = 1
private const val ISSUES_URL = "https://github.com/kojira/nosnya/issues"

/** 利用規約とプライバシー from the settings (iOS TermsView). */
@Composable
fun TermsScreen(onBack: () -> Unit) {
    val context = LocalContext.current
    Scaffold(topBar = { BackTopBar(stringResource(R.string.terms_privacy), onBack) }) { inner ->
        Column(Modifier.fillMaxSize().padding(inner).verticalScroll(rememberScrollState()).padding(16.dp)) {
            Text(stringResource(R.string.terms_body), style = MaterialTheme.typography.bodyMedium)
            TextButton(onClick = { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(ISSUES_URL))) }) {
                Text(stringResource(R.string.contact_issues))
            }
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
                Text(stringResource(R.string.terms_body), style = MaterialTheme.typography.bodyMedium)
            }
            Button(onClick = { settings.termsAccepted = TERMS_VERSION }, Modifier.fillMaxWidth().padding(16.dp)) {
                Text(stringResource(R.string.agree_and_start), fontWeight = FontWeight.Bold, modifier = Modifier.padding(vertical = 6.dp))
            }
        }
    }
}
