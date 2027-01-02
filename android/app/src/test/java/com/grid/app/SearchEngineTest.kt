package com.grid.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Base64

class SearchEngineTest {

    @Test
    fun parsesOperatorsAndBangs() {
        val parsed = GridSearchEngine.parseQuery(
            "\"dragon ball\" -filler site:wikipedia.org filetype:pdf intitle:anime z"
        )
        assertEquals(listOf("dragon ball"), parsed.exactPhrases)
        assertEquals(listOf("filler"), parsed.exclusions)
        assertEquals("wikipedia.org", parsed.siteFilter)
        assertEquals("pdf", parsed.filetypeFilter)
        assertEquals(listOf("anime"), parsed.intitleTerms)
        assertTrue(parsed.core.contains("z"))
        assertNull(parsed.bang)

        val yt = GridSearchEngine.parseQuery("!yt dragon ball z")
        assertNotNull(yt.bang)
        assertTrue(yt.bang!!.url.contains("youtube.com"))
        assertTrue(yt.bang!!.url.contains("dragon"))

        val arcade = GridSearchEngine.parseQuery("!arcade")
        assertEquals("grid://arcade", arcade.bang?.url)

        val pacman = GridSearchEngine.parseQuery("!pacman")
        assertEquals("grid://arcade?play=1&game=pacman", pacman.bang?.url)

        val settings = GridSearchEngine.parseQuery("!settings")
        assertEquals("grid://settings", settings.bang?.url)

        // Desktop-only !couch should not trigger a bang on Android.
        val couch = GridSearchEngine.parseQuery("!couch movies")
        assertNull(couch.bang)
    }

    @Test
    fun evaluatesLocalInstantAnswersAndGuardsNonMath() {
        val calc = GridSearchEngine.evalCalculator("(12 + 8) * 3")
        assertNotNull(calc)
        assertEquals("60", calc!!.optString("result"))

        val sqrt = GridSearchEngine.evalCalculator("sqrt(144)")
        assertEquals("12", sqrt?.optString("result"))

        val pow = GridSearchEngine.evalCalculator("2^10")
        assertEquals("1024", pow?.optString("result"))

        assertNull(GridSearchEngine.evalCalculator("dbz"))
        assertNull(GridSearchEngine.evalCalculator("2026"))
        assertNull(GridSearchEngine.evalCalculator("hello world"))

        val temp = GridSearchEngine.evalUnitConversion("100 c to f")
        assertNotNull(temp)
        assertEquals("212", temp!!.optString("result_text"))

        val dist = GridSearchEngine.evalUnitConversion("10 km to m")
        assertEquals("10000", dist?.optString("result_text"))

        val color = GridSearchEngine.parseColorQuery("#ff5500")
        assertNotNull(color)
        assertEquals("#FF5500", color!!.optString("hex"))
        assertEquals(255, color.optInt("r"))
        assertEquals(85, color.optInt("g"))

        val uuid = GridSearchEngine.evalUtilityTool("uuid")
        assertNotNull(uuid)
        assertEquals("utility", uuid!!.optString("kind"))
        assertEquals("uuid", uuid.optString("tool"))

        val time = GridSearchEngine.evalWorldTime("time in tokyo")
        assertNotNull(time)
    }

    @Test
    fun unwrapsTrackingAndRedirectUrls() {
        val target = "https://en.wikipedia.org/wiki/Dragon_Ball_Z"
        val b64 = Base64.getUrlEncoder().withoutPadding().encodeToString(target.toByteArray())
        val bingHref = "https://www.bing.com/ck/a?!&&p=abc&u=a1$b64&ntb=1"
        assertEquals(target, GridSearchEngine.unwrapBingUrl(bingHref))

        val ddgHref = "//duckduckgo.com/l/?uddg=https%3A%2F%2Fen.wikipedia.org%2Fwiki%2FDragon_Ball_Z&rut=123"
        assertEquals(target, GridSearchEngine.unwrapDdgUrl(ddgHref))

        val tracked = "https://example.com/post?id=42&utm_source=news&utm_medium=email&fbclid=xyz&gclid=123"
        assertEquals("https://example.com/post?id=42", GridSearchEngine.stripTrackingParams(tracked))
    }

    @Test
    fun parsesBingDdgSuggestAndNewsPayloads() {
        val bingHtml = """
            <li class="b_algo">
              <h2><a href="https://en.wikipedia.org/wiki/Dragon_Ball_Z">Dragon Ball Z - Wikipedia</a></h2>
              <div class="b_caption"><p>Dragon Ball Z is a Japanese anime television series.</p></div>
            </li>
            <div id="sp_requery"><span>Showing results for <a href="/search?q=python">python</a></span></div>
            <div class="b_rs"><ul><li><a href="/search?q=dbz+episodes">dbz episodes</a></li></ul></div>
        """.trimIndent()
        val (bingItems, bingDym, bingRelated) = GridSearchEngine.parseBingWebHtml(bingHtml)
        assertEquals(1, bingItems.size)
        assertEquals("Dragon Ball Z - Wikipedia", bingItems[0].title)
        assertEquals("python", bingDym)
        assertTrue(bingRelated.contains("dbz episodes"))

        val ddgLiteHtml = """
            <a rel="nofollow" class="result-link" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Frust-lang.org%2F">Rust Language</a>
            <td class="result-snippet">A language empowering everyone to build reliable software.</td>
        """.trimIndent()
        val liteItems = GridSearchEngine.parseDdgLiteHtml(ddgLiteHtml)
        assertEquals(1, liteItems.size)
        assertEquals("https://rust-lang.org/", liteItems[0].url)
        assertTrue(liteItems[0].snippet.contains("reliable software"))

        val suggest = GridSearchEngine.parseGoogleSuggestJson("""["dbz",["dbz","dragon ball z","dbz episodes"]]""")
        assertEquals(listOf("dbz", "dragon ball z", "dbz episodes"), suggest)

        val rss = """
            <rss><channel>
              <item>
                <title>Rust Compiler Release Launches Today</title>
                <link>https://news.example.com/rust-2</link>
                <pubDate>Mon, 01 Jan 2027 10:00:00 GMT</pubDate>
                <description>Big release today.</description>
              </item>
              <item>
                <title>Rust Compiler Release Launches Globally</title>
                <link>https://other.example.com/rust-2</link>
                <pubDate>Mon, 01 Jan 2027 10:05:00 GMT</pubDate>
                <description>Big release today.</description>
              </item>
            </channel></rss>
        """.trimIndent()
        val parsedNews = GridSearchEngine.parseNewsRss(rss, isBing = false)
        assertEquals(2, parsedNews.size)
        assertEquals(1, GridSearchEngine.dedupeNews(parsedNews).size)
    }

    @Test
    fun filtersLocaleMismatchesAndForeignScriptTitles() {
        val enNz = GridSearchEngine.parseBcp47("en_NZ")!!
        assertEquals("en-NZ", enNz.tag)
        assertEquals("en", enNz.lang)
        assertEquals("NZ", enNz.region)
        assertEquals("nz-en", enNz.ddgKl())

        assertTrue(GridSearchEngine.isMismatchedWikiSubdomain("ja.wikipedia.org", "en"))
        assertFalse(GridSearchEngine.isMismatchedWikiSubdomain("en.wikipedia.org", "en"))
        assertFalse(GridSearchEngine.isMismatchedWikiSubdomain("ja.wikipedia.org", "ja"))

        assertTrue(GridSearchEngine.isForeignScriptTitle("ドラゴンボールZ - Wikipedia", "dbz", enNz))
        assertFalse(GridSearchEngine.isForeignScriptTitle("Dragon Ball Z - Wikipedia", "dbz", enNz))

        val jaJp = GridSearchEngine.parseBcp47("ja-JP")!!
        assertFalse(GridSearchEngine.isForeignScriptTitle("ドラゴンボールZ - Wikipedia", "dbz", jaJp))
    }

    @Test
    fun ranksPopularEntityFirstAndSelectsAccurateKnowledgePanel() {
        val enNz = GridSearchEngine.parseBcp47("en-NZ")!!
        val parsed = GridSearchEngine.parseQuery("dbz")

        val radar = GridSearchEngine.WebResult(
            title = "dBZ (meteorology) - Wikipedia",
            url = "https://en.wikipedia.org/wiki/DBZ_(meteorology)",
            displayUrl = "en.wikipedia.org > wiki > DBZ_(meteorology)",
            siteName = "Wikipedia",
            domain = "en.wikipedia.org",
            snippet = "dBZ is a logarithmic dimensionless technical unit used in radar."
        )
        val anime = GridSearchEngine.WebResult(
            title = "Dragon Ball Z - Wikipedia",
            url = "https://en.wikipedia.org/wiki/Dragon_Ball_Z",
            displayUrl = "en.wikipedia.org > wiki > Dragon_Ball_Z",
            siteName = "Wikipedia",
            domain = "en.wikipedia.org",
            snippet = "Dragon Ball Z (DBZ) is a Japanese anime television series."
        )
        val jpWiki = GridSearchEngine.WebResult(
            title = "ドラゴンボールZ - Wikipedia",
            url = "https://ja.wikipedia.org/wiki/DBZ",
            displayUrl = "ja.wikipedia.org > wiki > DBZ",
            siteName = "Wikipedia",
            domain = "ja.wikipedia.org",
            snippet = "アニメ作品"
        )
        val views = mapOf(
            GridSearchEngine.canonicalDedupKey(radar.url) to 800L,
            GridSearchEngine.canonicalDedupKey(anime.url) to 180_000L
        )

        val ranked = GridSearchEngine.fuseAndRankWeb(
            lists = listOf(Triple("Wikipedia", 0.90, listOf(radar, anime, jpWiki))),
            parsed = parsed,
            boostedDomains = emptyList(),
            blockedDomains = emptyList(),
            locale = enNz,
            wikiViews = views
        )
        assertTrue(ranked.none { it.domain == "ja.wikipedia.org" })
        assertEquals(anime.url, ranked.first().url)

        val ddgKp = GridSearchEngine.KnowledgePanel(
            title = "DBZ (meteorology)",
            subtitle = "Unit of measure",
            description = "Radar reflectivity unit.",
            imageUrl = null,
            wikiUrl = radar.url,
            officialUrl = null
        )
        val wikiKp = GridSearchEngine.KnowledgePanel(
            title = "Dragon Ball Z",
            subtitle = "Japanese anime television series",
            description = "Dragon Ball Z is a Japanese anime television series produced by Toei Animation.",
            imageUrl = null,
            wikiUrl = anime.url,
            officialUrl = null
        )
        val chosen = GridSearchEngine.mergeKnowledgePanel(ddgKp, wikiKp, topWikiViews = 180_000L, ddgViews = 800L)
        assertEquals("Dragon Ball Z", chosen?.title)
    }

    @Test
    fun ranksPrimaryGoldResultsAboveTangentialWikiOnlyHit() {
        val enNz = GridSearchEngine.parseBcp47("en-NZ")!!
        val parsed = GridSearchEngine.parseQuery("gold")

        val goldPrice = GridSearchEngine.WebResult(
            title = "Gold Price Charts & Historical Data - GoldPrice.org",
            url = "https://goldprice.org/",
            displayUrl = "goldprice.org",
            siteName = "GoldPrice",
            domain = "goldprice.org",
            snippet = "Live gold spot price."
        )
        val kitco = GridSearchEngine.WebResult(
            title = "Price of Gold Per Ounce - KITCO",
            url = "https://www.kitco.com/charts/gold",
            displayUrl = "kitco.com > charts > gold",
            siteName = "KITCO",
            domain = "kitco.com",
            snippet = "Gold spot chart."
        )
        val goldWiki = GridSearchEngine.WebResult(
            title = "Gold - Wikipedia",
            url = "https://en.wikipedia.org/wiki/Gold",
            displayUrl = "en.wikipedia.org > wiki > Gold",
            siteName = "Wikipedia",
            domain = "en.wikipedia.org",
            snippet = "Gold is a chemical element."
        )
        val andrewGold = GridSearchEngine.WebResult(
            title = "Andrew Gold",
            url = "https://en.wikipedia.org/wiki/Andrew_Gold",
            displayUrl = "en.wikipedia.org > wiki > Andrew_Gold",
            siteName = "Wikipedia",
            domain = "en.wikipedia.org",
            snippet = "American singer and musician."
        )
        val views = mapOf(
            GridSearchEngine.canonicalDedupKey(goldWiki.url) to 21_757L,
            GridSearchEngine.canonicalDedupKey(andrewGold.url) to 6_571L
        )
        val ranked = GridSearchEngine.fuseAndRankWeb(
            lists = listOf(
                Triple("Bing", 2.40, listOf(goldPrice, kitco, goldWiki)),
                Triple("Wikipedia", 0.75, listOf(andrewGold, goldWiki))
            ),
            parsed = parsed,
            boostedDomains = emptyList(),
            blockedDomains = emptyList(),
            locale = enNz,
            wikiViews = views
        )
        assertTrue(ranked.first().title.contains("Gold") && !ranked.first().title.contains("Andrew"))
        val goldIdx = ranked.indexOfFirst { it.url == goldWiki.url }
        val andrewIdx = ranked.indexOfFirst { it.url == andrewGold.url }
        assertTrue("Gold - Wikipedia ($goldIdx) must outrank Andrew Gold ($andrewIdx)", goldIdx < andrewIdx)
    }

    @Test
    fun avoidsFalseDidYouMeanForAcronyms() {
        val wikiAnime = GridSearchEngine.WebResult(
            title = "Dragon Ball Z",
            url = "https://en.wikipedia.org/wiki/Dragon_Ball_Z",
            displayUrl = "en.wikipedia.org",
            siteName = "Wikipedia",
            domain = "en.wikipedia.org",
            snippet = "Dragon Ball Z (DBZ) anime."
        )
        val dymDbz = GridSearchEngine.selectDidYouMean(
            query = "dbz",
            bingDym = "dbs",
            wikiDym = "dbs",
            googleSuggest = listOf("dbz", "dbz episodes", "dbz characters"),
            webResults = listOf(wikiAnime, wikiAnime),
            wikiItems = listOf(wikiAnime)
        )
        assertNull(dymDbz)

        val dymTypo = GridSearchEngine.selectDidYouMean(
            query = "pythn",
            bingDym = "python",
            wikiDym = "python",
            googleSuggest = listOf("python"),
            webResults = emptyList(),
            wikiItems = emptyList()
        )
        assertEquals("python", dymTypo)
    }

    @Test
    fun detectsLocalIntentAndParsesNominatimPlaces() {
        assertEquals("coffee", GridSearchEngine.detectLocalIntent("coffee near me"))
        assertEquals("pharmacy", GridSearchEngine.detectLocalIntent("nearest pharmacy"))
        assertEquals("best pizza", GridSearchEngine.detectLocalIntent("best pizza around here?"))
        assertEquals("ramen", GridSearchEngine.detectLocalIntent("ramen nearby"))
        assertEquals("hardware store", GridSearchEngine.detectLocalIntent("hardware store in my area"))
        assertEquals("bakery", GridSearchEngine.detectLocalIntent("local bakery"))
        assertNull(GridSearchEngine.detectLocalIntent("near me"))
        assertNull(GridSearchEngine.detectLocalIntent("gold"))
        assertNull(GridSearchEngine.detectLocalIntent("dbz"))
        assertNull(GridSearchEngine.detectLocalIntent("rust tutorial"))

        val dist = GridSearchEngine.haversineKm(-36.8485, 174.7633, -36.8585, 174.7633)
        assertTrue("expected ~1.11km, got $dist", dist in 1.0..1.25)

        val json = """[
            {"name":"Far Cafe","type":"cafe","lat":"-36.8685","lon":"174.7633","display_name":"Far Cafe, Auckland","address":{"house_number":"99","road":"Queen St","city":"Auckland"}},
            {"name":"Close Cafe","type":"coffee_shop","lat":"-36.8495","lon":"174.7633","display_name":"Close Cafe, Auckland","address":{"house_number":"1","road":"Shortland St","suburb":"CBD","city":"Auckland"}}
        ]"""
        val places = GridSearchEngine.parseNominatimPlacesJson(json, -36.8485, 174.7633)
        assertEquals(2, places.length())
        val first = places.getJSONObject(0)
        assertEquals("Close Cafe", first.getString("name"))
        assertEquals("coffee shop", first.getString("category"))
        assertEquals("1 Shortland St, CBD, Auckland", first.getString("address"))
        assertTrue(first.getString("osm_url").contains("openstreetmap.org"))
        assertTrue(first.getString("maps_url").contains("google.com/maps/search"))
        assertTrue(first.getDouble("distance_km") < places.getJSONObject(1).getDouble("distance_km"))
    }

    @Test
    fun parsesBingAttrH2AndPrefersMainstreamAndLocalResults() {
        val bingAttrH2 = """
            <li class="b_algo"><h2 class="b_topTitle"><a href="https://example.co.nz/coffee">Best Coffee NZ</a></h2><div class="b_caption"><p>Top cafes across NZ.</p></div></li>
        """.trimIndent()
        val (bItems, _, _) = GridSearchEngine.parseBingWebHtml(bingAttrH2)
        assertEquals(1, bItems.size)
        assertEquals("Best Coffee NZ", bItems[0].title)

        assertEquals("cafe", GridSearchEngine.mapLocalOsmCategory("coffee"))
        assertEquals("fuel", GridSearchEngine.mapLocalOsmCategory("gas station"))
        assertEquals("fuel", GridSearchEngine.mapLocalOsmCategory("petrol"))
        assertEquals("supermarket", GridSearchEngine.mapLocalOsmCategory("groceries"))
        assertNull(GridSearchEngine.mapLocalOsmCategory("pharmacy"))

        val enNz = GridSearchEngine.parseBcp47("en-NZ")!!
        fun mk(url: String, title: String, snip: String): GridSearchEngine.WebResult {
            val dom = GridSearchEngine.domainFromUrl(url)
            return GridSearchEngine.WebResult(title, url, dom, dom, dom, snip)
        }

        val parsed = GridSearchEngine.parseQuery("coffee maker")
        val bing = listOf(
            mk("https://www.wirecutter.com/coffee", "Best Coffee Makers", "Reviews."),
            mk("https://www.consumerreports.org/coffee", "Coffee Maker Ratings", "Lab tests."),
            mk("https://www.breville.com/coffee", "Breville Espresso", "Machines."),
            mk("https://en.wikipedia.org/wiki/Coffeemaker", "Coffeemaker - Wikipedia", "Appliance.")
        )
        val wiki = listOf(
            mk("https://en.wikipedia.org/wiki/Coffeemaker", "Coffeemaker", "Wiki appliance."),
            mk("https://en.wikipedia.org/wiki/Espresso_machine", "Espresso machine", "Low view wiki."),
            mk("https://en.wikipedia.org/wiki/Coffee", "Coffee", "Popular beverage.")
        )
        val views = mapOf(
            GridSearchEngine.canonicalDedupKey("https://en.wikipedia.org/wiki/Coffeemaker") to 12_000L,
            GridSearchEngine.canonicalDedupKey("https://en.wikipedia.org/wiki/Espresso_machine") to 5_000L,
            GridSearchEngine.canonicalDedupKey("https://en.wikipedia.org/wiki/Coffee") to 60_000L
        )
        val ranked = GridSearchEngine.fuseAndRankWeb(
            lists = listOf(Triple("Bing", 2.40, bing), Triple("Wikipedia", 0.45, wiki)),
            parsed = parsed,
            boostedDomains = emptyList(),
            blockedDomains = emptyList(),
            locale = enNz,
            wikiViews = views
        )
        assertFalse(ranked[0].domain.endsWith("wikipedia.org"))
        assertTrue(ranked.none { it.url.endsWith("/Espresso_machine") })
        assertTrue(ranked.take(4).count { it.domain.endsWith("wikipedia.org") } <= 1)

        val localParsed = GridSearchEngine.parseQuery("coffee near me")
        val localRanked = GridSearchEngine.fuseAndRankWeb(
            lists = listOf(
                Triple(
                    "Bing",
                    2.40,
                    listOf(
                        mk("https://en.wikipedia.org/wiki/Coffee", "Coffee - Wikipedia", "Drink."),
                        mk("https://www.mojo.coffee/locations", "Mojo Coffee", "Cafes."),
                        mk("https://www.yelp.com/coffee", "Yelp Coffee", "Top coffee shops."),
                        mk("https://www.localcafe.co.nz/", "Local Cafe NZ", "Best coffee near you.")
                    )
                )
            ),
            parsed = localParsed,
            boostedDomains = emptyList(),
            blockedDomains = emptyList(),
            locale = enNz,
            wikiViews = emptyMap()
        )
        assertEquals("localcafe.co.nz", localRanked[0].domain)
        assertTrue(localRanked.last().domain.endsWith("wikipedia.org"))
    }

    @Test
    fun triggersBareConverterAndUtilityModules() {
        val nz = GridSearchEngine.parseBcp47("en-NZ")!!
        val us = GridSearchEngine.parseBcp47("en-US")!!
        assertEquals(Triple(1.0, "NZD", "USD"), GridSearchEngine.detectCurrencyQuery("currency converter", nz))
        assertEquals(Triple(1.0, "USD", "EUR"), GridSearchEngine.detectCurrencyQuery("exchange rates", us))
        assertEquals("Length", GridSearchEngine.evalUnitConversion("unit converter")?.optString("category"))
        assertEquals("Temperature", GridSearchEngine.evalUnitConversion("temperature converter")?.optString("category"))
        assertEquals("color", GridSearchEngine.parseColorQuery("color converter")?.optString("kind"))
        assertEquals("tip", GridSearchEngine.evalUtilityTool("tip calculator")?.optString("tool"))
        assertEquals("percent", GridSearchEngine.evalUtilityTool("percentage calculator")?.optString("tool"))
        assertEquals("wordcount", GridSearchEngine.evalUtilityTool("word counter")?.optString("tool"))
    }
}
