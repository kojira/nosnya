package io.kojira.nosnya

import java.util.Locale

/**
 * The language the app shows (MainActivity.localized). Not Locale.getDefault(): Android sets
 * that back to the device's language when the configuration changes, such as the screen size.
 */
@Volatile var appLocale: Locale = Locale.getDefault()

/**
 * The core writes some status lines in Japanese; in English they are translated
 * here, by pattern (iOS AppLanguage.coreMessage). Anything after ": " (relay detail)
 * stays as it is; unknown lines are shown as they are.
 */
object CoreText {
    private val patterns: List<Pair<Regex, (List<String>) -> String>> = listOf(
        Regex("^クラスタはオフ。あなたのリレーリスト（NIP-65）の (.+?) 台を使用$") to { f -> "Cluster off. Using ${f[0]} relays from your NIP-65 list." },
        Regex("^(.+?) のメンバー (.+?) 台から (.+?) 台を使用$") to { f -> "${f[0]} members: ${f[1]} • Active: ${f[2]}" },
        Regex("^(.+?) の申告が見つからないため、既定のリレーを使用$") to { f -> "No announcement for ${f[0]}. Using default relays." },
        Regex("^(.+?) の相互 peer がまだないため、既定のリレーを使用$") to { f -> "No mutual peers for ${f[0]}. Using default relays." },
    )
    private val fixed = mapOf(
        "クラスタはオフ。リレーリスト（NIP-65）が見つからないため、既定のリレーを使用" to "Cluster off. No NIP-65 list; using default relays.",
        "クラスタはオフ。既定のリレーを使用" to "Cluster off. Using default relays.",
        "混雑" to "Busy",
        "申告が古い" to "Stale announcement",
        "load なし" to "Unknown load",
        "social を受けない" to "Social not accepted",
        "国の制限" to "Region restriction",
        "質問を入力してください" to "Enter a question",
        "選択肢は 2〜10 個にしてください" to "A poll needs 2 to 10 options",
        "空の選択肢があります" to "An option is empty",
        "同じ選択肢があります" to "Two options are the same",
        "締め切りが過ぎています" to "The end time has already passed",
        "今のステータスをリレーで確かめられませんでした。まだ保存していません。もう一度試してください" to "Could not check your current status on the relays. Nothing was saved. Try again.",
        "保存している間に、別の端末でステータスが変わりました。もう一度保存してください" to "Your status was changed on another device meanwhile. Save again.",
        "ステータスが長すぎて保存できません" to "The status is too long to save.",
        "期限が過ぎています。選び直してください" to "That time has passed. Choose again.",
        "前の保存がまだ終わっていません" to "The previous save has not finished yet.",
        "アカウントが変わったため、保存していません" to "The account changed, so nothing was saved.",
        "署名アプリが内容を変えたため、保存していません" to "The signing app changed the content, so nothing was saved.",
    )

    fun localize(value: String): String {
        if (appLocale.language == "ja") return value
        val pieces = value.split(": ")
        val head = pieces.first()
        val message = fixed[head] ?: patterns.firstNotNullOfOrNull { (re, f) -> re.find(head)?.let { f(it.groupValues.drop(1)) } } ?: head
        return (listOf(message) + pieces.drop(1)).joinToString(": ")
    }
}
