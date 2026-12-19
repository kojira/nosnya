package io.kojira.nosnya

import android.widget.Toast
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.AccessTime
import androidx.compose.material.icons.outlined.Brush
import androidx.compose.material.icons.outlined.GridView
import androidx.compose.material.icons.outlined.MusicNote
import androidx.compose.material.icons.outlined.Palette
import androidx.compose.material.icons.outlined.Group
import androidx.compose.material.icons.outlined.Person
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import uniffi.nosnya_core.normalizeCreativeTags

/** Sections of the creative tab (iOS DrawingSection). */
private enum class CreativeSection(val icons: List<ImageVector>, val label: Int) {
    New(listOf(Icons.Outlined.AccessTime), R.string.section_new),
    Collab(listOf(Icons.Outlined.Group), R.string.section_collab),
    Palettes(listOf(Icons.Outlined.Palette), R.string.palette),
    Mine(listOf(Icons.Outlined.Person), R.string.me),
}

private val filterIcons = listOf(
    Triple(WorkFilter.All, listOf(Icons.Outlined.GridView), R.string.filter_all),
    Triple(WorkFilter.Art, listOf(Icons.Outlined.Brush), R.string.filter_art),
    Triple(WorkFilter.Music, listOf(Icons.Outlined.MusicNote), R.string.filter_music),
    Triple(WorkFilter.Mixed, listOf(Icons.Outlined.Brush, Icons.Outlined.MusicNote), R.string.filter_mixed),
)

/** The 創作 tab: the gallery of drawings and songs, palettes, and new works (iOS CreativeTab / DrawingGallery). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CreativeTab(model: AppModel) {
    PostStackHost(model, model.creativeStack) {
        Scaffold(contentWindowInsets = WindowInsets(0), topBar = { CenterAlignedTopAppBar(title = { Text(stringResource(R.string.creative)) }, actions = { SignalButton(model) }) }) { inner ->
            Box(Modifier.fillMaxSize().padding(top = inner.calculateTopPadding())) { DrawingGallery(model, model.creativeStack) }
        }
    }
}

/** icons side by side in one segment, with a spoken label (iOS SegmentIcon) */
@Composable
private fun SegmentIcons(icons: List<ImageVector>, label: String) {
    androidx.compose.foundation.layout.Row(Modifier.semantics { contentDescription = label }, horizontalArrangement = Arrangement.spacedBy(3.dp)) {
        icons.forEach { Icon(it, null, Modifier.padding(0.dp)) }
    }
}

/** A drawing draft or a song draft, newest first in 自分 (iOS MineDraft). */
private sealed interface MineDraft {
    val key: String
    val modified: Long
    data class Art(val id: String, override val modified: Long) : MineDraft { override val key get() = "art:$id" }
    data class Song(val draft: StudioDraft) : MineDraft {
        override val key get() = "song:" + draft.id
        override val modified get() = draft.modified
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DrawingGallery(model: AppModel, stack: NavStack<PostRoute>) {
    val context = LocalContext.current
    var section by rememberSaveable { mutableStateOf(CreativeSection.New) }
    var filter by rememberSaveable { mutableStateOf(WorkFilter.All) }
    var query by remember { mutableStateOf(WorkQuery()) }
    var choose by remember { mutableStateOf(false) }
    var starting by remember { mutableStateOf(false) }
    var drafts by remember { mutableStateOf<List<Pair<String, Long>>>(emptyList()) }
    var scores by remember { mutableStateOf<List<StudioDraft>>(emptyList()) }
    var rows by remember { mutableStateOf<List<GalleryWork>>(emptyList()) }
    var version by remember { mutableStateOf(0uL) }
    var requested by remember { mutableStateOf(false) }
    var refreshing by remember { mutableStateOf(false) }
    val owner = model.npub?.let { model.engine.myPubkey() } ?: ""
    val deleteFailed = stringResource(R.string.delete_failed_short)

    fun refresh() {
        drafts = DrawDrafts.list()
        scores = if (owner.isEmpty()) emptyList() else StudioDraft.load(owner)
        model.engine.openDrawings(); model.engine.requestScores(); requested = true
        version = model.engine.creativeVersion()
    }

    DisposableEffect(owner) {
        rows = emptyList()
        refresh()
        onDispose {
            model.engine.closeDrawings()
            if (SongPlayer.owner?.startsWith(GALLERY_PLAY_PREFIX) == true) SongPlayer.stop()
        }
    }
    // the gallery shows again after a pushed screen: drafts may have changed
    LaunchedEffect(stack.top == null) { if (stack.top == null) { drafts = DrawDrafts.list(); scores = if (owner.isEmpty()) emptyList() else StudioDraft.load(owner) } }
    LaunchedEffect(model.tick) { version = model.engine.creativeVersion() }
    LaunchedEffect(owner, version, requested) {
        val request = requested
        if (!request) delay(220)
        val result = model.read { GalleryWork.load(it, owner, request) }
        if (result != rows) rows = result
        if (request) requested = false
        refreshing = false
    }

    val scoped = rows.filter { r ->
        (section != CreativeSection.Mine || r.mine) && (section != CreativeSection.Collab || r.open) && filter.includes(r.drawing != null, r.music != null)
    }
    Box(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize()) {
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp)) {
                CreativeSection.entries.forEachIndexed { i, s ->
                    SegmentedButton(section == s, { section = s }, SegmentedButtonDefaults.itemShape(i, CreativeSection.entries.size), icon = {}) {
                        SegmentIcons(s.icons, stringResource(s.label))
                    }
                }
            }
            if (section == CreativeSection.Palettes) {
                PublicPaletteGallery(model, owner) { starting = true }
            } else {
                SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(start = 14.dp, end = 14.dp, bottom = 8.dp)) {
                    filterIcons.forEachIndexed { i, (f, icons, label) ->
                        SegmentedButton(filter == f, { filter = f }, SegmentedButtonDefaults.itemShape(i, filterIcons.size), icon = {}) {
                            SegmentIcons(icons, stringResource(label))
                        }
                    }
                }
                WorkQueryBar(query, WorkQuery.frequent(scoped.map { it.tags }), Modifier.padding(start = 14.dp, end = 14.dp, bottom = 8.dp)) { query = it }
                val visible = scoped.filter { query.matches(it.title, it.tags) }
                val mineDrafts = if (section != CreativeSection.Mine) emptyList() else
                    (drafts.map { MineDraft.Art(it.first, it.second) } + scores.map { MineDraft.Song(it) })
                        .sortedWith(compareByDescending<MineDraft> { it.modified }.thenBy { it.key })
                        .filter { item ->
                            when (item) {
                                // drafts have no published tags; a song draft matches its tag input
                                is MineDraft.Art -> query.isEmpty && filter.includes(true, DrawDrafts.meta(item.id)?.song != null)
                                is MineDraft.Song -> filter.includes(item.draft.score.scenes.isNotEmpty(), true) &&
                                    (query.isEmpty || query.matches(item.draft.score.title, normalizeCreativeTags(item.draft.score.tagText)))
                            }
                        }
                PullToRefreshBox(refreshing, { refreshing = true; refresh() }, Modifier.fillMaxSize()) {
                    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 90.dp),
                        verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        items(mineDrafts, key = { it.key }, contentType = { it::class.simpleName }) { item ->
                            when (item) {
                                is MineDraft.Art -> DraftCard(item.id,
                                    open = { stack.push(PostRoute.DrawEdit(DrawStart.Draft(item.id))) },
                                    delete = { DrawDrafts.delete(item.id); drafts = DrawDrafts.list() })
                                is MineDraft.Song -> SongDraftCard(item.draft.score.title,
                                    open = { model.studio = StudioSession(owner, item.draft) },
                                    delete = {
                                        runCatching { item.draft.remove(owner) }.onSuccess { scores = scores.filter { it.id != item.draft.id } }
                                            .onFailure { Toast.makeText(context, deleteFailed, Toast.LENGTH_SHORT).show() }
                                    })
                            }
                        }
                        items(visible, key = { "work:" + it.id }, contentType = { "work" }) { row ->
                            GalleryCard(row) {
                                val d = row.drawing
                                if (d != null && row.opensDrawing) stack.push(PostRoute.Drawing(d.pubkey, d.identifier)) else stack.push(PostRoute.Song(row.id))
                            }
                        }
                        if (visible.isEmpty() && mineDrafts.isEmpty()) item(contentType = "empty") {
                            Text(stringResource(R.string.no_works), Modifier.fillMaxWidth().padding(16.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
            }
        }
        Box(Modifier.align(Alignment.BottomEnd)) {
            NewWorkButton(stringResource(R.string.new_work)) { choose = true }
            DropdownMenu(choose, { choose = false }) {
                DropdownMenuItem({ Text(stringResource(R.string.new_drawing_action)) }, { choose = false; starting = true })
                DropdownMenuItem({ Text(stringResource(R.string.compose)) }, { choose = false; model.studio = StudioSession(owner, StudioDraft(score = StudioScore())) }, enabled = owner.isNotEmpty())
            }
        }
    }
    if (starting) NewDrawingSheet({ starting = false }) { pixel, grid -> starting = false; stack.push(PostRoute.DrawEdit(DrawStart.New(pixel, grid))) }
}

