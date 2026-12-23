// Used by scripts/licenses.py: prints what the release build of the app ships,
//   group:name <tab> version <tab> license names of the POM (or its parents), "|" between <tab> url <tab> file
import javax.xml.parsers.DocumentBuilderFactory
import org.w3c.dom.Element

allprojects {
    if (path != ":app") return@allprojects
    tasks.register("licenseInputs") {
        doLast {
            fun Element.child(tag: String): Element? =
                (0 until childNodes.length).map { childNodes.item(it) }.filterIsInstance<Element>().firstOrNull { it.tagName == tag }
            fun Element.text(tag: String) = child(tag)?.textContent?.trim().orEmpty()
            fun pom(group: String, name: String, version: String): Element? =
                project.dependencies.createArtifactResolutionQuery().forModule(group, name, version)
                    .withArtifacts(MavenModule::class.java, MavenPomArtifact::class.java).execute()
                    .resolvedComponents.flatMap { it.getArtifacts(MavenPomArtifact::class.java) }
                    .filterIsInstance<ResolvedArtifactResult>().firstOrNull()
                    ?.let { DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(it.file).documentElement }

            configurations.getByName("releaseRuntimeClasspath").resolvedConfiguration.resolvedArtifacts.forEach { a ->
                val id = a.moduleVersion.id
                val own = pom(id.group, id.name, id.version)
                var at = own
                var licenses = ""
                while (at != null && licenses.isEmpty()) {
                    val list = at.child("licenses")?.getElementsByTagName("name")
                    licenses = (0 until (list?.length ?: 0)).joinToString("|") { list!!.item(it).textContent.trim() }
                    at = at.child("parent")?.let { pom(it.text("groupId"), it.text("artifactId"), it.text("version")) }
                }
                println(listOf("DEP", "${id.group}:${id.name}", id.version, licenses, own?.text("url").orEmpty(), a.file.path).joinToString("\t"))
            }
        }
    }
}
