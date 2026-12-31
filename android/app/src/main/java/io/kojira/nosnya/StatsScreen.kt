package io.kojira.nosnya

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import java.util.TimeZone
import kotlinx.coroutines.delay
import uniffi.nosnya_core.OwnStats
import uniffi.nosnya_core.StatsPeriod

/** What the statistics screen shows, kept while a person, post or channel is open over it. */
class StatsVisit {
    var period by mutableStateOf(StatsPeriod.MONTH)
        private set
    var stats by mutableStateOf<OwnStats?>(null)
    var allPeople by mutableStateOf(false)
    val scroll = ScrollState(0)
    private var account by mutableStateOf<String?>(null)

    fun show(period: StatsPeriod) {
        if (period == this.period) return
        this.period = period
        clear()
    }

    /** The numbers of another account are never shown, not even until `belongsTo` is called. */
    fun statsOf(account: String?): OwnStats? = stats.takeIf { account != null && account == this.account }

    fun belongsTo(account: String?) {
        if (this.account != null && this.account != account) clear()
        this.account = account
    }

    private fun clear() {
        stats = null
        allPeople = false
    }
}

/**
 * Statistics about the user's own account (iOS StatsView). The core collects from the
 * relays in use while this screen is on top, and counts on the device.
 */
@Composable
fun StatsScreen(model: AppModel, visit: StatsVisit, stack: NavStack<PostRoute>, onBack: () -> Unit) {
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    // back on a finished screen: news are fetched without a line that moves the cards
    var quiet by remember { mutableStateOf(false) }
    // asks again after a failure
    var attempt by remember { mutableIntStateOf(0) }
    // here, not when the loop below is cancelled: that comes later, and could stop the next run
    DisposableEffect(lifecycle) {
        val watch = LifecycleEventObserver { _, event -> if (event == Lifecycle.Event.ON_STOP) model.engine.stopOwnStats() }
        lifecycle.addObserver(watch)
        onDispose { lifecycle.removeObserver(watch); model.engine.stopOwnStats() }
    }
    LaunchedEffect(visit, visit.period, attempt, model.npub) {
        visit.belongsTo(model.npub)
        // logged out while this was open under another tab
        if (model.npub == null) {
            onBack()
            return@LaunchedEffect
        }
        lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            quiet = visit.stats?.let { !it.loading && !it.noRelay && it.failedRelays == 0u } ?: false
            follow(model, visit)
        }
    }
    Scaffold(topBar = { BackTopBar(stringResource(R.string.stats_title), onBack) }) { inner ->
        Column(
            Modifier.fillMaxSize().padding(inner).verticalScroll(visit.scroll).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp), horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            PeriodPicker(visit.period) { visit.show(it) }
            val stats = visit.statsOf(model.npub)
            if (stats == null) {
                CircularProgressIndicator(Modifier.padding(top = 60.dp))
            } else {
                Status(stats, quiet) { model.engine.retryRelays(); attempt += 1 }
                StatsCards(stats, visit, stack)
                if (!stats.isEmpty) Source(stats)
            }
        }
    }
}

/** Collects until the screen goes away; looks for news once a second. */
private suspend fun follow(model: AppModel, visit: StatsVisit) {
    val period = visit.period
    model.engine.startOwnStats(period)
    var shown = ""
    while (true) {
        // the days and hours are those of the device, which may move to another time zone
        val version = model.engine.ownStatsVersion() + TimeZone.getDefault().id
        // the text of a popular post may still be on its way
        if (version != shown || visit.stats?.posts?.any { it.text.isEmpty() } == true) {
            var new = model.read { it.ownStats(period) }
            // the records are still being read: only the first numbers are asked for more often
            while (new == null && visit.stats == null) {
                delay(100)
                new = model.read { it.ownStats(period) }
            }
            if (new != null) {
                shown = version
                visit.update(new)
            }
        }
        delay(1_000)
    }
}

/** One card after the other: all of them in one frame would make scrolling stutter. */
private suspend fun StatsVisit.update(new: OwnStats) {
    var s = stats ?: run { stats = new; return }
    val steps = listOf<(OwnStats) -> OwnStats>(
        { it.copy(people = new.people) },
        {
            it.copy(
                bars = new.bars, countedFrom = new.countedFrom,
                characters = new.characters, textPosts = new.textPosts, charactersPerPost = new.charactersPerPost,
            )
        },
        { it.copy(hours = new.hours) },
        { it.copy(posts = new.posts) },
        { it.copy(reactionsUsed = new.reactionsUsed, reactionsReceived = new.reactionsReceived) },
        { it.copy(channels = new.channels) },
        { new },
    )
    for (step in steps) {
        val next = step(s)
        if (next == s) continue
        s = next
        stats = s
        delay(50)
    }
}

val OwnStats.isEmpty: Boolean
    get() = people.isEmpty() && bars.isEmpty() && posts.isEmpty() && reactionsUsed.isEmpty() && reactionsReceived.isEmpty() && channels.isEmpty()

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PeriodPicker(period: StatsPeriod, onPick: (StatsPeriod) -> Unit) {
    val label = stringResource(R.string.stats_period)
    val periods = listOf(StatsPeriod.MONTH to R.string.stats_month, StatsPeriod.YEAR to R.string.stats_year, StatsPeriod.ALL to R.string.stats_all)
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().semantics { contentDescription = label }) {
        periods.forEachIndexed { i, (p, name) ->
            SegmentedButton(selected = period == p, onClick = { onPick(p) }, shape = SegmentedButtonDefaults.itemShape(i, periods.size)) { Text(stringResource(name)) }
        }
    }
}

@Composable
private fun Status(s: OwnStats, quiet: Boolean, onRetry: () -> Unit) {
    val style = MaterialTheme.typography.bodySmall
    val secondary = MaterialTheme.colorScheme.onSurfaceVariant
    if (s.loading && (!quiet || s.isEmpty)) {
        Row(Modifier.semantics(mergeDescendants = true) {}, horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
            Text(stringResource(R.string.stats_collecting, s.received.toString()), style = style.tabular(), color = secondary)
        }
    } else if (!s.loading && (s.noRelay || s.failedRelays > 0u)) {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(Ph.WifiSlash, null, Modifier.size(18.dp), tint = secondary)
            Text(
                if (s.noRelay) stringResource(R.string.stats_no_relay) else stringResource(R.string.stats_failed_relays, s.failedRelays.toString()),
                Modifier.weight(1f, fill = false), style = style, color = secondary,
            )
            FilledTonalButton(onClick = onRetry) { Icon(Ph.ArrowClockwise, stringResource(R.string.stats_retry), Modifier.size(18.dp)) }
        }
    }
    if (s.isEmpty && !s.loading && !s.noRelay) {
        Column(Modifier.padding(top = 60.dp), verticalArrangement = Arrangement.spacedBy(10.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            Icon(Ph.ChartBar, null, Modifier.size(40.dp), tint = secondary)
            Text(stringResource(R.string.stats_empty), style = MaterialTheme.typography.bodyMedium, color = secondary)
        }
    }
}

@Composable
private fun Source(s: OwnStats) {
    val from = s.countedFrom
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        Text(
            stringResource(R.string.stats_source) + if (s.cut && from != null) "\n" + stringResource(R.string.stats_cut, statsDate(from)) else "",
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center,
        )
    }
}
