# Lets Songjar keep one yt-dlp running and ask it for songs one by one: a video id per line goes in.
# Starting yt-dlp again for every song takes twice as long.
import sys

from yt_dlp.extractor.common import InfoExtractor


class SongjarIE(InfoExtractor):
    _VALID_URL = r'songjar:ask'

    def _real_extract(self, url):
        def asked():
            for line in iter(sys.stdin.readline, ''):
                yield self.url_result(f'https://www.youtube.com/watch?v={line.strip()}', 'Youtube')
        return self.playlist_result(asked(), 'songjar')


# yt-dlp can remember its analysis of YouTube's player, which halves the time per song. That is
# off by default only because the files are large and pile up. Songjar deletes the old ones.
try:
    from yt_dlp.extractor.youtube.jsc._builtin.ejs import EJSBaseJCP
    EJSBaseJCP._ENABLE_PREPROCESSED_PLAYER_CACHE = True
except ImportError:
    pass
