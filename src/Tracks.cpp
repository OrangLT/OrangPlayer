#include "Tracks.h"
#include <QCoreApplication>
#include <QDir>
#include <QDirIterator>
#include <QFile>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QRegularExpression>
#include <QSettings>
#include <QStandardPaths>
#include <QUrl>
#include <QUrlQuery>
#include <algorithm>

namespace Tracks {
static QVariantMap localTrack(const QString &path)
{
    QFileInfo fi(path);
    return {{"source", "local"}, {"id", fi.absoluteFilePath()}, {"path", fi.absoluteFilePath()},
            {"title", fi.completeBaseName()}};
}

QVariantMap fromUrl(const QString &raw)
{
    QString text = raw.trimmed();
    if (text.size() > 1 && (text.startsWith('"') || text.startsWith('\'')) && text.back() == text.front())
        text = text.mid(1, text.size() - 2);
    if (text.isEmpty())
        return {};

    static const QRegularExpression spotifyUri(R"(^spotify:track:([A-Za-z0-9]{22})$)");
    if (auto m = spotifyUri.match(text); m.hasMatch())
        return {{"source", "spotify"}, {"id", m.captured(1)}};

    if (text.startsWith("~/"))
        text = QDir::homePath() + text.mid(1);
    if (QDir::isAbsolutePath(QDir::fromNativeSeparators(text)))
        return QFileInfo::exists(text) ? localTrack(QDir::fromNativeSeparators(text)) : QVariantMap();

    const QUrl url(text);
    if (url.isLocalFile())
        return QFileInfo::exists(url.toLocalFile()) ? localTrack(url.toLocalFile()) : QVariantMap();
    if (url.scheme() != "http" && url.scheme() != "https")
        return {};

    const QString host = url.host().remove(QRegularExpression("^(www|m)\\."));
    const QUrlQuery query(url);
    const QStringList parts = url.path().split('/', Qt::SkipEmptyParts);

    if (host == "youtube.com" || host == "music.youtube.com" || host == "youtu.be") {
        QString id = query.queryItemValue("v");
        if (host == "youtu.be" && !parts.isEmpty())
            id = parts[0];
        else if (parts.size() >= 2 && (parts[0] == "shorts" || parts[0] == "live" || parts[0] == "embed"))
            id = parts[1];
        if (id.isEmpty())
            return {};
        return {{"source", host == "music.youtube.com" ? "ytmusic" : "youtube"}, {"id", id}};
    }
    if (host == "soundcloud.com" && parts.size() >= 2)
        return {{"source", "soundcloud"}, {"id", url.path()}, {"url", url.toString(QUrl::RemoveQuery)}};
    if (host == "open.spotify.com") {
        const auto at = parts.indexOf("track");
        if (at >= 0 && at + 1 < parts.size())
            return {{"source", "spotify"}, {"id", parts[at + 1]}};
        return {};
    }
    return {{"source", "url"}, {"id", text}, {"url", text}, {"title", url.fileName().isEmpty() ? text : url.fileName()}};
}

QString key(const QVariantMap &t)
{
    return t.value("source").toString() + ':' + t.value("id").toString();
}

QString playable(const QVariantMap &t)
{
    const QString lp = t.value("localPath").toString();
    if (!lp.isEmpty() && QFileInfo::exists(lp))
        return lp;
    const QString src = t.value("source").toString(), id = t.value("id").toString();
    if (src == "local")
        return t.value("path").toString();
    if (src == "youtube")
        return "https://www.youtube.com/watch?v=" + id;
    if (src == "ytmusic")
        return "https://music.youtube.com/watch?v=" + id;
    if (src == "spotify" && !t.value("match").toString().isEmpty())
        return "https://www.youtube.com/watch?v=" + t.value("match").toString();
    return t.value("url").toString();
}

bool audioSource(const QVariantMap &t)
{
    const QString src = t.value("source").toString();
    return src == "ytmusic" || src == "soundcloud";
}

static const QStringList audioSuffixes = {
    "mp3", "flac", "ogg", "oga", "opus", "m4a", "aac", "wav", "wv", "ape", "aiff", "aif", "mka", "mpc", "tta", "dsf", "wma", "alac"};
static const QStringList videoSuffixes = {
    "mp4", "mkv", "webm", "avi", "mov", "wmv", "flv", "m4v", "ts", "m2ts", "mpg", "mpeg", "3gp", "ogv"};

bool isMediaFile(const QString &path)
{
    const QString suffix = QFileInfo(path).suffix().toLower();
    return audioSuffixes.contains(suffix) || videoSuffixes.contains(suffix);
}

bool isAudioFile(const QString &path)
{
    return audioSuffixes.contains(QFileInfo(path).suffix().toLower());
}

QVariantList open(const QString &pathOrUrl)
{
    QString path = pathOrUrl;
    if (path.startsWith("file://"))
        path = QUrl(path).toLocalFile();
    if (path.startsWith("~/"))
        path = QDir::homePath() + path.mid(1);
    const QFileInfo fi(path);
    if (fi.isDir()) {
        QStringList files;
        QDirIterator it(fi.absoluteFilePath(), QDir::Files, QDirIterator::Subdirectories | QDirIterator::FollowSymlinks);
        while (it.hasNext())
            if (const QString f = it.next(); isMediaFile(f))
                files << f;
        files.sort(Qt::CaseInsensitive);
        QVariantList out;
        for (const auto &f : files)
            out << localTrack(f);
        return out;
    }
    if (fi.isFile() && QStringList{"m3u", "m3u8", "pls"}.contains(fi.suffix().toLower())) {
        QFile f(fi.absoluteFilePath());
        if (!f.open(QIODevice::ReadOnly))
            return {};
        return parsePlaylist(QString::fromUtf8(f.readAll()), fi.absolutePath());
    }
    const QVariantMap t = fromUrl(pathOrUrl);
    return t.isEmpty() ? QVariantList() : QVariantList{t};
}

QVariantList parsePlaylist(const QString &text, const QString &baseDir)
{
    QVariantList out;
    QString pendingTitle;
    const bool pls = text.contains(QRegularExpression(R"(^\s*\[playlist\])", QRegularExpression::CaseInsensitiveOption | QRegularExpression::MultilineOption));
    static const QRegularExpression plsFile(R"(^File\d+=(.*)$)", QRegularExpression::CaseInsensitiveOption);
    for (QString line : text.split('\n')) {
        line = line.trimmed();
        if (line.isEmpty())
            continue;
        if (line.startsWith("#EXTINF:")) {
            const auto comma = line.indexOf(',');
            pendingTitle = comma >= 0 ? line.mid(comma + 1).trimmed() : QString();
            continue;
        }
        if (line.startsWith('#'))
            continue;
        if (pls) {
            const auto m = plsFile.match(line);
            if (!m.hasMatch())
                continue;
            line = m.captured(1).trimmed();
        }
        QString entry = line;
        if (!entry.contains("://") && !QDir::isAbsolutePath(QDir::fromNativeSeparators(entry)) && !entry.startsWith('~'))
            entry = QDir(baseDir).absoluteFilePath(entry);
        QVariantMap t = fromUrl(entry);
        if (t.isEmpty())
            continue;
        if (!pendingTitle.isEmpty()) {
            const auto dash = pendingTitle.indexOf(" - ");
            if (dash > 0) {
                t["artist"] = pendingTitle.left(dash);
                t["title"] = pendingTitle.mid(dash + 3);
            } else {
                t["title"] = pendingTitle;
            }
            pendingTitle.clear();
        }
        out << t;
    }
    return out;
}

QVariantList parseLrc(const QString &text)
{
    static const QRegularExpression stamp(R"(\[(\d+):(\d+(?:[.:]\d+)?)\])");
    QList<QPair<double, QString>> lines;
    bool timed = false;
    for (const QString &raw : text.split('\n')) {
        QString line = raw.trimmed();
        QList<double> times;
        auto it = stamp.globalMatch(line);
        int end = 0;
        while (it.hasNext()) {
            auto m = it.next();
            if (m.capturedStart() != end)
                break;
            times << m.captured(1).toInt() * 60 + QString(m.captured(2)).replace(':', '.').toDouble();
            end = m.capturedEnd();
        }
        line = line.mid(end).trimmed();
        if (times.isEmpty()) {
            if (!line.startsWith('['))
                lines.append({-1, line});
            continue;
        }
        timed = true;
        for (double t : times)
            lines.append({t, line});
    }
    QVariantList out;
    if (timed) {
        lines.removeIf([](const auto &l) { return l.first < 0; });
        std::stable_sort(lines.begin(), lines.end(), [](const auto &a, const auto &b) { return a.first < b.first; });
    } else {
        while (!lines.isEmpty() && lines.first().second.isEmpty())
            lines.removeFirst();
    }
    for (const auto &l : lines)
        out << QVariantMap{{"time", l.first}, {"text", l.second}};
    return out;
}

QString downloadFolder()
{
    const QString music = QStandardPaths::writableLocation(QStandardPaths::MusicLocation);
    return QSettings().value("downloads/folder", (music.isEmpty() ? QDir::homePath() + "/Music" : music) + "/OrangPlayer").toString();
}

QString ytdlp()
{
#ifdef Q_OS_WIN
    const QString own = QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/orangplayer/bin/yt-dlp.exe";
    const QString shipped = QCoreApplication::applicationDirPath() + "/yt-dlp.exe";
    if (!QFileInfo::exists(own) && QFileInfo::exists(shipped) && QDir().mkpath(QFileInfo(own).path()))
        QFile::copy(shipped, own);
    return QFileInfo::exists(own) ? own : shipped;
#else
    const QString own = QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/orangplayer/bin/yt-dlp";
    return QFileInfo(own).isExecutable() ? own : QStringLiteral("yt-dlp");
#endif
}

QVariantMap fromYtdlp(const QVariantMap &e)
{
    const QString ie = e.value("ie_key", e.value("extractor_key")).toString();
    const QString url = e.value("webpage_url", e.value("url")).toString();
    QString artist = e.value("artist", e.value("channel", e.value("uploader"))).toString();
    artist.remove(QRegularExpression(R"(\s+-\s+Topic$)"));
    QVariantMap t{{"title", e.value("track", e.value("title"))}, {"artist", artist}};
    if (e.value("duration").toDouble() > 0)
        t["duration"] = e.value("duration").toDouble();
    if (!e.value("album").toString().isEmpty())
        t["album"] = e.value("album");
    if (const QString d = e.value("description").toString().simplified(); !d.isEmpty())
        t["description"] = d.left(300);
    QString art;
    int best = -1;
    for (const auto &v : e.value("thumbnails").toList()) {
        const QVariantMap th = v.toMap();
        const int size = th.value("width").toInt() * th.value("height").toInt() + th.value("preference").toInt() * 1000000;
        if (size >= best) {
            best = size;
            art = th.value("url").toString();
        }
    }
    if (ie.compare("Youtube", Qt::CaseInsensitive) == 0 || ie.startsWith("YoutubeTab", Qt::CaseInsensitive)) {
        const QString id = e.value("id").toString();
        t["source"] = url.contains("music.youtube.com") ? "ytmusic" : "youtube";
        t["id"] = id;
        t["art"] = art.isEmpty() ? "https://i.ytimg.com/vi/" + id + "/hqdefault.jpg" : art;
    } else if (ie.compare("Soundcloud", Qt::CaseInsensitive) == 0) {
        t["source"] = "soundcloud";
        t["id"] = e.value("id").toString();
        t["url"] = url.contains("soundcloud.com") && !url.contains("api.soundcloud.com") ? url : e.value("url").toString();
        if (!art.isEmpty())
            t["art"] = art;
    } else {
        t["source"] = "url";
        t["id"] = url;
        t["url"] = url;
        if (!art.isEmpty())
            t["art"] = art;
    }
    return t;
}

QVariantMap shared(const QVariantMap &t)
{
    static const QRegularExpression spotifyId(R"(^[A-Za-z0-9]{22}$)"), youtubeId(R"(^[A-Za-z0-9_-]{11}$)"),
        soundcloudPath(R"(^/[A-Za-z0-9_-]{1,100}/[A-Za-z0-9_-]{1,200}$)"), isrc(R"(^[A-Za-z0-9]{12}$)");
    // covers only from the services, other hosts would see who is listening
    static const QStringList artHosts{"scdn.co", "ytimg.com", "googleusercontent.com", "ggpht.com", "sndcdn.com"};
    const QString src = t.value("source").toString(), id = t.value("id").toString();
    QVariantMap out;
    if (src == "spotify" && spotifyId.match(id).hasMatch()) {
        out = {{"source", src}, {"id", id}};
        if (const QString m = t.value("match").toString(); youtubeId.match(m).hasMatch())
            out["match"] = m;
        if (const QString i = t.value("isrc").toString(); isrc.match(i).hasMatch())
            out["isrc"] = i;
    } else if ((src == "youtube" || src == "ytmusic") && youtubeId.match(id).hasMatch()) {
        out = {{"source", src}, {"id", id}};
    } else if (src == "soundcloud") {
        const QUrl url(t.value("url").toString(), QUrl::StrictMode);
        if (url.scheme() != "https" || url.host() != "soundcloud.com" || url.hasQuery() || url.hasFragment()
            || !soundcloudPath.match(url.path()).hasMatch())
            return {};
        out = {{"source", src}, {"id", url.path()}, {"url", "https://soundcloud.com" + url.path()}};
    } else {
        return {};
    }
    for (const char *k : {"title", "artist", "album"})
        if (const QString v = t.value(k).toString().simplified(); !v.isEmpty())
            out[k] = v.left(200);
    if (const double d = t.value("duration").toDouble(); d > 0 && d < 86400)
        out["duration"] = d;
    const QUrl art(t.value("art").toString(), QUrl::StrictMode);
    if (art.scheme() == "https" && t.value("art").toString().size() < 500
        && std::any_of(artHosts.begin(), artHosts.end(), [&](const QString &h) { return art.host() == h || art.host().endsWith('.' + h); }))
        out["art"] = art.toString();
    return out;
}

QString containerFormat(const QByteArray &h)
{
    auto at = [&](int i) { return i < h.size() ? quint8(h[i]) : 0; };
    if (h.startsWith("OggS"))
        return "ogg";
    if (h.startsWith("\x1A\x45\xDF\xA3"))
        return "matroska";
    if (h.mid(4, 4) == "ftyp")
        return "mp4";
    if (h.startsWith("fLaC"))
        return "flac";
    if (h.startsWith("RIFF") && h.mid(8, 4) == "WAVE")
        return "wav";
    if (h.startsWith("ID3"))
        return "mp3";
    if (at(0) == 0xFF && (at(1) & 0xE0) == 0xE0)
        return (at(1) & 0x06) == 0 ? "aac" : "mp3";
    return {};
}

static QString normalized(QString s)
{
    s = s.toLower();
    s.remove(QRegularExpression(R"(\([^)]*\)|\[[^\]]*\])"));
    s.remove(QRegularExpression(R"(\s(feat|ft)\..*$)"));
    s.remove(QRegularExpression(R"([^\p{L}\p{N}]+)"));
    return s;
}

QList<int> duplicates(const QVariantList &tracks)
{
    struct Seen { QString isrc, name; double duration; };
    QList<Seen> seen;
    QList<int> out;
    for (int i = 0; i < tracks.size(); ++i) {
        const QVariantMap t = tracks[i].toMap();
        const QString isrc = t.value("isrc").toString();
        const QString name = normalized(t.value("artist").toString()) + '|' + normalized(t.value("title").toString());
        const double dur = t.value("duration").toDouble();
        bool dup = false;
        for (const auto &s : std::as_const(seen)) {
            if (!isrc.isEmpty() && isrc == s.isrc)
                dup = true;
            else if (name == s.name && name.size() > 1)
                dup = dur <= 0 || s.duration <= 0 || qAbs(dur - s.duration) <= 3;
            if (dup)
                break;
        }
        if (dup)
            out << i;
        else
            seen << Seen{isrc, name, dur};
    }
    return out;
}

static QStringList words(const QString &s)
{
    QString n = s.normalized(QString::NormalizationForm_KD).toLower();
    n.remove(QRegularExpression(R"(\p{M})"));
    return n.split(QRegularExpression(R"([^\p{L}\p{N}]+)"), Qt::SkipEmptyParts);
}

QString bestMatch(const QVariantMap &song, const QVariantList &candidates, double maxDiff)
{
    static const QStringList variants{"live", "remix", "cover", "karaoke", "instrumental", "acoustic", "sped", "slowed", "nightcore",
                                      "reverb", "8d", "reverse", "mashup", "loop", "hour", "hours", "boosted", "demo", "unplugged"};
    static const QStringList noise{"official", "video", "audio", "music", "lyrics", "lyric", "hd", "4k", "mv", "visualizer", "visualiser",
                                   "topic", "remastered", "remaster", "version", "feat", "ft", "with", "explicit", "clean"};
    const QString title = song.value("title").toString();
    QString core = title.section(" - ", 0, 0);
    core.remove(QRegularExpression(R"(\((feat|ft|with)\.?\s[^)]*\))", QRegularExpression::CaseInsensitiveOption));
    const QStringList want = words(core);
    const QStringList full = words(title + ' ' + song.value("album").toString());
    const QString artist = words(song.value("artist").toString().section(", ", 0, 0)).join(QString());
    const QStringList artistWords = words(song.value("artist").toString());
    const double duration = song.value("duration").toDouble();
    if (want.isEmpty())
        return {};

    QString best;
    double bestScore = -1e9;
    for (const auto &v : candidates) {
        const QVariantMap c = v.toMap();
        const QStringList have = words(c.value("title").toString());
        const QStringList by = words(c.value("artist").toString());
        bool variant = false;
        for (const QString &w : variants)
            variant |= have.contains(w) != full.contains(w);
        const double found = std::count_if(want.begin(), want.end(), [&](const QString &w) { return have.contains(w); });
        const double diff = duration > 0 && c.value("duration").toDouble() > 0 ? qAbs(duration - c.value("duration").toDouble()) : maxDiff / 2;
        const bool sameArtist = artist.isEmpty() || (by + have).join(QString()).contains(artist);
        if (variant || found / want.size() < 0.7 || diff > maxDiff || !sameArtist)
            continue;
        const double extra = std::count_if(have.begin(), have.end(), [&](const QString &w) {
            return !full.contains(w) && !artistWords.contains(w) && !by.contains(w) && !noise.contains(w);
        });
        const double score = 40 * found / want.size() - diff - 3 * extra;
        if (score > bestScore) {
            bestScore = score;
            best = c.value("id").toString();
        }
    }
    return best;
}

QString captionsToLrc(const QByteArray &json3)
{
    QString out;
    int lines = 0;
    for (const auto &e : QJsonDocument::fromJson(json3).object().value("events").toArray()) {
        QString text;
        for (const auto &s : e.toObject().value("segs").toArray())
            text += s.toObject().value("utf8").toString();
        text.remove(QRegularExpression(R"(\[[^\]]*\]|[♪♫]+)"));
        text = text.simplified();
        if (text.isEmpty())
            continue;
        const qint64 ms = e.toObject().value("tStartMs").toInteger();
        out += QString::asprintf("[%02lld:%02lld.%02lld]", ms / 60000, ms / 1000 % 60, ms / 10 % 100) + text + '\n';
        ++lines;
    }
    return lines >= 5 ? out : QString();
}

QString formatTime(double s)
{
    if (s < 0 || s != s)
        s = 0;
    const int t = int(s);
    return t >= 3600 ? QString::asprintf("%d:%02d:%02d", t / 3600, t / 60 % 60, t % 60)
                     : QString::asprintf("%d:%02d", t / 60, t % 60);
}

}
