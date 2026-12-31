package com.nava.app

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class YouTubeSearchTest {

    private val ytInitialDataSample = """
        {
          "responseContext": {"visitorData": "abc"},
          "contents": {
            "twoColumnSearchResultsRenderer": {
              "primaryContents": {
                "sectionListRenderer": {
                  "contents": [
                    {
                      "itemSectionRenderer": {
                        "contents": [
                          {"adSlotRenderer": {"adSlot": {"renderer": {}}}},
                          {"videoRenderer": {
                            "videoId": "dQw4w9WgXcQ",
                            "title": {"runs": [{"text": "Rick Astley - "}, {"text": "Never Gonna Give You Up"}]},
                            "ownerText": {"runs": [{"text": "Rick Astley", "navigationEndpoint": {}}]},
                            "lengthText": {"simpleText": "3:33"},
                            "shortViewCountText": {"simpleText": "1.6B views"},
                            "publishedTimeText": {"simpleText": "16 years ago"},
                            "thumbnail": {"thumbnails": [
                              {"url": "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg?x=1", "width": 480},
                              {"url": "//i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg?sqp=abc", "width": 360}
                            ]}
                          }},
                          {"videoRenderer": {
                            "videoId": "9bZkp7q19f0",
                            "title": {"simpleText": "PSY - GANGNAM STYLE"},
                            "longBylineText": {"runs": [{"text": "officialpsy"}]},
                            "lengthText": {"simpleText": "4:13"},
                            "viewCountText": {"simpleText": "5,280,000,000 views"},
                            "thumbnail": {"thumbnails": []}
                          }},
                          {"videoRenderer": {
                            "videoId": "dQw4w9WgXcQ",
                            "title": {"simpleText": "Duplicate should be dropped"},
                            "ownerText": {"runs": [{"text": "dup"}]}
                          }}
                        ]
                      }
                    },
                    {
                      "itemSectionRenderer": {
                        "contents": [
                          {"shelfRenderer": {"content": {"richShelfRenderer": {"contents": [
                            {"richItemRenderer": {"content": {"videoRenderer": {
                              "videoId": "kJQP7kiw5Fk",
                              "title": {"runs": [{"text": "Luis Fonsi - Despacito"}]},
                              "ownerText": {"runs": [{"text": "Luis Fonsi"}]},
                              "lengthText": {"simpleText": "4:42"},
                              "shortViewCountText": {"simpleText": "8.5B views"}
                            }}}}
                          ]}}}}
                        ]
                      }
                    }
                  ]
                }
              }
            }
          }
        }
    """.trimIndent()

    @Test
    fun parseSearchResults_readsVideoRenderersInOrder() {
        val items = YouTubeSearch.parseSearchResults(ytInitialDataSample)
        assertEquals(3, items.size)

        val first = items[0]
        assertEquals("dQw4w9WgXcQ", first.videoId)
        assertEquals("Rick Astley - Never Gonna Give You Up", first.title)
        assertEquals("Rick Astley", first.channel)
        assertEquals("3:33", first.duration)
        assertEquals("1.6B views", first.views)
        assertEquals("16 years ago", first.published)
        assertEquals("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg?sqp=abc", first.thumbUrl)

        val second = items[1]
        assertEquals("9bZkp7q19f0", second.videoId)
        assertEquals("PSY - GANGNAM STYLE", second.title)
        assertEquals("officialpsy", second.channel)
        assertEquals("4:13", second.duration)
        assertEquals("5,280,000,000 views", second.views)
        assertEquals("https://i.ytimg.com/vi/9bZkp7q19f0/mqdefault.jpg", second.thumbUrl)

        val third = items[2]
        assertEquals("kJQP7kiw5Fk", third.videoId)
        assertEquals("Luis Fonsi - Despacito", third.title)
        assertEquals("Luis Fonsi", third.channel)
    }

    @Test
    fun parseSearchResults_supportsOnResponseReceivedCommandsLayout() {
        val json = """
            {"onResponseReceivedCommands":[{"appendContinuationItemsAction":{"continuationItems":[
              {"itemSectionRenderer":{"contents":[
                {"videoRenderer":{"videoId":"abcdefghijk","title":{"runs":[{"text":"One"}]},"ownerText":{"runs":[{"text":"Chan"}]},"lengthText":{"simpleText":"1:00"}}}
              ]}}
            ]}}]}
        """.trimIndent()
        val items = YouTubeSearch.parseSearchResults(json)
        assertEquals(1, items.size)
        assertEquals("abcdefghijk", items[0].videoId)
        assertEquals("One", items[0].title)
        assertEquals("1:00", items[0].duration)
    }

    @Test
    fun parseSearchResults_returnsEmptyOnGarbage() {
        assertTrue(YouTubeSearch.parseSearchResults("not json").isEmpty())
        assertTrue(YouTubeSearch.parseSearchResults("{}").isEmpty())
        assertTrue(YouTubeSearch.parseSearchResults("[1,2,3]").isEmpty())
    }

    @Test
    fun parseSearchResults_ignoresShortOrMissingIdsAndEmptyTitles() {
        val json = """
            {"contents":{"twoColumnSearchResultsRenderer":{"primaryContents":{"sectionListRenderer":{"contents":[
              {"itemSectionRenderer":{"contents":[
                {"videoRenderer":{"videoId":"short","title":{"simpleText":"Bad"}}},
                {"videoRenderer":{"title":{"simpleText":"No id"}}},
                {"videoRenderer":{"videoId":"abcdefghijk","title":{"simpleText":"   "}}}
              ]}}
            ]}}}}}
        """.trimIndent()
        assertTrue(YouTubeSearch.parseSearchResults(json).isEmpty())
    }

    @Test
    fun extractYtInitialData_pullsBalancedJsonFromHtml() {
        val html = """
            <!DOCTYPE html><html><head><script nonce="x">var ytInitialData = {"contents":{"a":1},"s":"closing } brace"};</script></head></html>
        """.trimIndent()
        val json = YouTubeSearch.extractYtInitialData(html)
        assertNotNull(json)
        val obj = JSONObject(json!!)
        assertEquals(1, obj.getJSONObject("contents").getInt("a"))
        assertEquals("closing } brace", obj.getString("s"))
        assertNull(YouTubeSearch.extractYtInitialData("<html>no data here</html>"))
    }

    @Test
    fun parseInput_detectsLinksIdsAndSearchPhrases() {
        val id = "dQw4w9WgXcQ"
        assertEquals(
            YouTubeInput.Video(id),
            YouTubeSearch.parseInput("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
        )
        assertEquals(YouTubeInput.Video(id), YouTubeSearch.parseInput("youtu.be/dQw4w9WgXcQ"))
        assertEquals(YouTubeInput.Video(id), YouTubeSearch.parseInput("  dQw4w9WgXcQ  "))

        assertEquals(
            YouTubeInput.Search("lofi hip hop radio"),
            YouTubeSearch.parseInput("lofi hip hop radio")
        )
        assertEquals(
            YouTubeInput.Search("how youtube works"),
            YouTubeSearch.parseInput("  how   youtube works  ")
        )
        assertEquals(
            YouTubeInput.Search("آموزش پایتون"),
            YouTubeSearch.parseInput("آموزش پایتون")
        )
        assertEquals(
            YouTubeInput.Search("Dr. Robot trailer"),
            YouTubeSearch.parseInput("Dr. Robot trailer")
        )

        // Malformed or non-YouTube links must not turn into searches.
        assertEquals(
            YouTubeInput.Invalid,
            YouTubeSearch.parseInput("https://www.youtube.com/watch?v=short")
        )
        assertEquals(
            YouTubeInput.Invalid,
            YouTubeSearch.parseInput("https://example.com/watch?v=dQw4w9WgXcQ")
        )
        assertEquals(YouTubeInput.Invalid, YouTubeSearch.parseInput("example.com/page"))
        assertEquals(YouTubeInput.Invalid, YouTubeSearch.parseInput("www.google.com"))
        assertEquals(YouTubeInput.Invalid, YouTubeSearch.parseInput("   "))
        assertEquals(YouTubeInput.Invalid, YouTubeSearch.parseInput(""))
    }

    @Test
    fun looksLikeUrl_distinguishesDomainsFromPhrases() {
        assertTrue(YouTubeSearch.looksLikeUrl("https://www.youtube.com/watch?v=short"))
        assertTrue(YouTubeSearch.looksLikeUrl("www.youtube.com"))
        assertTrue(YouTubeSearch.looksLikeUrl("example.com/watch?v=x"))
        assertFalse(YouTubeSearch.looksLikeUrl("lofi hip hop"))
        assertFalse(YouTubeSearch.looksLikeUrl("Dr. Robot trailer"))
        assertFalse(YouTubeSearch.looksLikeUrl(""))
    }
}
