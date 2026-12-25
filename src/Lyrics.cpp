#include "Lyrics.h"
#include "Library.h"
#include "Player.h"
#include "Tracks.h"
#include <QFile>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QNetworkAccessManager>
#include <QNetworkReply>
#include <QProcess>
#include <QRegularExpression>
#include <QUrlQuery>
#include <algorithm>
#include <functional>
#include <taglib/fileref.h>
#include <taglib/tpropertymap.h>

Lyrics *Lyrics::s_instance = nullptr;

Lyrics *Lyrics::create(QQmlEngine *, QJSEngine *)
{
    QJSEngine::setObjectOwnership(s_instance, QJSEngine::CppOwnership);
    return s_instance;
}

Lyrics::Lyrics(QObject *parent) : QObject(parent), m_net(new QNetworkAccessManager(this))
{
    s_instance = this;
    connect(Player::instance(), &Player::trackChanged, this, &Lyrics::load);
    connect(Player::instance(), &Player::positionChanged, this, &Lyrics::updateCurrent);
}

void Lyrics::setStatus(const QString &s)
{
    if (s != m_status) {
        m_status = s;
        emit statusChanged();
    }
}

QVariantMap Lyrics::guessFromTitle(const QString &raw)
{
    QString title = raw;
    title.remove(QRegularExpression(R"(\s*[\(\[][^\)\]]*(official|video|audio|lyric|visuali[sz]er|hd|4k|mv|live|remaster)[^\)\]]*[\)\]])",
                                    QRegularExpression::CaseInsensitiveOption));
    title = title.section(" | ", 0, 0).trimmed();
    static const QRegularExpression dash(R"(\s+[-–—]\s+)");
    const auto m = dash.match(title);
    QVariantMap out;
    if (m.hasMatch()) {
        out["artist"] = title.left(m.capturedStart()).trimmed();
        title = title.mid(m.capturedEnd()).trimmed();
    }
    title.remove(QRegularExpression(R"(\s+(feat|ft)\.?\s.*$)", QRegularExpression::CaseInsensitiveOption));
    out["title"] = title.remove('"').trimmed();
    return out;
}

void Lyrics::clear()
{
    if (m_lines.isEmpty() && m_current == -1)
        return;
    m_lines.clear();
    m_times.clear();
    m_synced = false;
    m_source.clear();
    m_current = -1;
    emit linesChanged();
    emit currentChanged();
}

void Lyrics::reload()
{
    if (!m_key.isEmpty())
        Library::instance()->cacheLyrics(m_key, {}, false, "cleared");
    m_captionsTried.remove(m_key);
    m_key.clear();
    load();
}

void Lyrics::load()
{
    const QVariantMap t = Player::instance()->track();
    const QString key = Tracks::key(t);
    if (key == m_key)
        return;
    if (!t.isEmpty() && (t.value("title").toString().isEmpty() || t.value("titleFromPlayer").toBool())
        && t.value("duration").toDouble() <= 0) {
        clear();
        setStatus("loading");
        return;
    }
    m_key = key;
    clear();
    if (t.isEmpty()) {
        setStatus("idle");
        return;
    }
    setStatus("loading");

    const QString path = !t.value("localPath").toString().isEmpty() ? t.value("localPath").toString() : t.value("path").toString();
    if (QFileInfo::exists(path)) {
        QFile lrc(QFileInfo(path).path() + '/' + QFileInfo(path).completeBaseName() + ".lrc");
        if (lrc.open(QIODevice::ReadOnly)) {
            const QString body = QString::fromUtf8(lrc.readAll());
            provide(key, body, body.contains(QRegularExpression(R"(\[\d+:\d+)")), "file");
            return;
        }
        TagLib::FileRef f(TAGLIB_PATH(path));
        if (!f.isNull()) {
            const auto props = f.properties();
            auto it = props.find("LYRICS");
            if (it != props.end() && !it->second.isEmpty()) {
                const QString body = QString::fromStdString(it->second.front().to8Bit(true));
                provide(key, body, body.contains(QRegularExpression(R"(\[\d+:\d+)")), "tags");
                return;
            }
        }
    }

    const bool video = t.value("source") == "youtube" || t.value("source") == "ytmusic";
    const QVariantMap cached = Library::instance()->cachedLyrics(key);
    if (!cached.isEmpty() && cached.value("source") != "cleared") {
        if (cached.value("body").toString().isEmpty())
            setStatus("none");
        else
            provide(key, cached.value("body").toString(), cached.value("synced").toBool(), cached.value("source").toString());
        if (video && cached.value("source") != "youtube" && cached.value("source") != "ytmusic")
            fetchCaptions(t.value("id").toString(), key);
        if (cached.value("source") == "lrclib")
            emit wanted(t);
        return;
    }
    emit wanted(t);
    if (video)
        fetchCaptions(t.value("id").toString(), key);
    fetchLrclib(t, key);
}

void Lyrics::provide(const QString &key, const QString &body, bool synced, const QString &source)
{
    if (key != m_key)
        return;
    if (m_synced && !synced)
        return;
    auto rank = [](const QString &s) { return s == "youtube" ? 2 : s == "ytmusic" || s == "spotify" ? 1 : 0; };
    if (m_synced == synced && rank(m_source) > rank(source))
        return;
    const QVariantList lines = Tracks::parseLrc(body);
    if (lines.isEmpty())
        return;
    m_lines = lines;
    m_synced = synced && lines.first().toMap().value("time").toDouble() >= 0;
    m_source = source;
    m_times.clear();
    for (const auto &l : lines)
        m_times << l.toMap().value("time").toDouble();
    if (source != "file" && source != "tags")
        Library::instance()->cacheLyrics(key, body, m_synced, source);
    emit linesChanged();
    setStatus("found");
    m_current = -1;
    updateCurrent();
}

void Lyrics::fetchLrclib(const QVariantMap &t, const QString &key)
{
    QString artist = t.value("artist").toString(), title = t.value("title").toString();
    const QVariantMap guess = guessFromTitle(title);
    // spotify and tagged " - " means "Song - Remastered 2011", not "Artist - Song"
    const bool known = !artist.isEmpty() && (t.value("source") == "spotify" || t.value("source") == "local");
    if (guess.contains("artist") && !known) {
        artist = guess["artist"].toString();
        title = guess["title"].toString();
    } else if (t.value("source") != "local" && t.value("source") != "spotify") {
        title = guess["title"].toString();
    }
    artist.remove(QRegularExpression(R"(\s+-\s+Topic$)"));
    if (title.isEmpty()) {
        setStatus("none");
        return;
    }
    const double duration = t.value("duration").toDouble();

    auto request = [this](const QString &path, const QUrlQuery &q) {
        QUrl url("https://lrclib.net" + path);
        url.setQuery(q);
        QNetworkRequest req(url);
        req.setHeader(QNetworkRequest::UserAgentHeader, "OrangPlayer/0.1 (https://github.com/OrangLT/OrangPlayer)");
        req.setTransferTimeout(10000);
        return m_net->get(req);
    };
    auto finish = [this, key](const QJsonObject &o) {
        if (key != m_key)
            return;
        const QString synced = o["syncedLyrics"].toString(), plain = o["plainLyrics"].toString();
        if (!synced.isEmpty())
            provide(key, synced, true, "lrclib");
        else if (!plain.isEmpty())
            provide(key, plain, false, "lrclib");
        else if (o["instrumental"].toBool())
            provide(key, "♪ Instrumental ♪", false, "lrclib");
        if (m_lines.isEmpty()) {
            Library::instance()->cacheLyrics(key, {}, false, "lrclib");
            setStatus("none");
        }
    };
    auto search = [=, this] {
        QUrlQuery q;
        q.addQueryItem("track_name", title);
        if (!artist.isEmpty())
            q.addQueryItem("artist_name", artist);
        auto *reply = request("/api/search", q);
        connect(reply, &QNetworkReply::finished, this, [=, this] {
            reply->deleteLater();
            // search is fuzzy, so the hit has to be the same song
            QHash<QString, QJsonObject> byId;
            QVariantList synced, all;
            for (const auto &v : QJsonDocument::fromJson(reply->readAll()).array()) {
                const QJsonObject o = v.toObject();
                const QString id = QString::number(o["id"].toInteger());
                byId[id] = o;
                const QVariantMap c{{"id", id}, {"title", o["trackName"].toString()}, {"artist", o["artistName"].toString()},
                                    {"duration", o["duration"].toDouble()}};
                all << c;
                if (!o["syncedLyrics"].toString().isEmpty())
                    synced << c;
            }
            const QVariantMap song{{"title", title}, {"artist", artist}, {"duration", duration}};
            QString id = Tracks::bestMatch(song, synced, 8);
            if (id.isEmpty())
                id = Tracks::bestMatch(song, all, 8);
            finish(byId.value(id));
        });
    };
    if (artist.isEmpty() || duration <= 0) {
        search();
        return;
    }
    QUrlQuery q;
    q.addQueryItem("artist_name", artist);
    q.addQueryItem("track_name", title);
    if (!t.value("album").toString().isEmpty())
        q.addQueryItem("album_name", t.value("album").toString());
    q.addQueryItem("duration", QString::number(qRound(duration)));
    auto *reply = request("/api/get", q);
    connect(reply, &QNetworkReply::finished, this, [=, this] {
        reply->deleteLater();
        if (reply->error() == QNetworkReply::NoError)
            finish(QJsonDocument::fromJson(reply->readAll()).object());
        else
            search();
    });
}

void Lyrics::fetchCaptions(const QString &videoId, const QString &key)
{
    if (m_captionsTried.contains(key))
        return;
    m_captionsTried << key;
    fetchYtMusic(videoId, key);
    auto *proc = new QProcess(this);
    connect(proc, &QProcess::finished, this, [this, proc, key] {
        proc->deleteLater();
        if (key != m_key)
            return;
        const QJsonObject info = QJsonDocument::fromJson(proc->readAllStandardOutput()).object();
        const QJsonObject subs = info["subtitles"].toObject();
        const QString lang = info["language"].toString();
        QStringList langs = subs.keys();
        langs.removeAll("live_chat");
        auto first = [&](auto pred) { const auto it = std::find_if(langs.begin(), langs.end(), pred); return it == langs.end() ? QString() : *it; };
        QString pick = lang.isEmpty() ? QString() : first([&](const QString &l) { return l == lang || l.startsWith(lang + '-'); });
        if (pick.isEmpty())
            pick = first([](const QString &l) { return l == "en" || l.startsWith("en-"); });
        if (pick.isEmpty())
            pick = langs.value(0);
        QString url;
        for (const auto &f : subs[pick].toArray())
            if (f.toObject()["ext"].toString() == "json3")
                url = f.toObject()["url"].toString();
        if (url.isEmpty())
            return;
        QNetworkRequest req{QUrl(url)};
        req.setTransferTimeout(10000);
        auto *reply = m_net->get(req);
        connect(reply, &QNetworkReply::finished, this, [this, reply, key] {
            reply->deleteLater();
            if (const QString lrc = Tracks::captionsToLrc(reply->readAll()); !lrc.isEmpty())
                provide(key, lrc, true, "youtube");
        });
    });
    proc->start(Tracks::ytdlp(), {"--no-warnings", "--skip-download", "--print", "%(.{language,subtitles})j",
                                  "https://www.youtube.com/watch?v=" + videoId});
}

static QJsonValue findKey(const QJsonValue &v, const QString &key, const std::function<bool(const QJsonValue &)> &ok = {})
{
    if (v.isObject()) {
        const QJsonObject o = v.toObject();
        if (o.contains(key) && (!ok || ok(o[key])))
            return o[key];
        for (const auto &c : o)
            if (const QJsonValue f = findKey(c, key, ok); !f.isUndefined())
                return f;
    } else if (v.isArray()) {
        for (const auto &c : v.toArray())
            if (const QJsonValue f = findKey(c, key, ok); !f.isUndefined())
                return f;
    }
    return QJsonValue::Undefined;
}

// only the android client gets timed lyrics
void Lyrics::fetchYtMusic(const QString &videoId, const QString &key)
{
    auto post = [this](const QString &endpoint, QJsonObject body, const QJsonObject &client) {
        body["context"] = QJsonObject{{"client", client}};
        QNetworkRequest req(QUrl("https://music.youtube.com/youtubei/v1/" + endpoint + "?prettyPrint=false"));
        req.setHeader(QNetworkRequest::ContentTypeHeader, "application/json");
        req.setRawHeader("Origin", "https://music.youtube.com");
        req.setTransferTimeout(10000);
        return m_net->post(req, QJsonDocument(body).toJson(QJsonDocument::Compact));
    };
    auto *next = post("next", {{"videoId", videoId}}, {{"clientName", "WEB_REMIX"}, {"clientVersion", "1.20250101.01.00"}, {"hl", "en"}});
    connect(next, &QNetworkReply::finished, this, [this, next, key, post] {
        next->deleteLater();
        const QJsonValue tab = findKey(QJsonDocument::fromJson(next->readAll()).object(), "browseEndpoint",
                                       [](const QJsonValue &b) { return b["browseId"].toString().startsWith("MPLY"); });
        if (key != m_key || tab.isUndefined())
            return;
        auto *lyrics = post("browse", {{"browseId", tab["browseId"].toString()}},
                            {{"clientName", "ANDROID_MUSIC"}, {"clientVersion", "7.21.50"}, {"androidSdkVersion", 30}, {"hl", "en"}});
        connect(lyrics, &QNetworkReply::finished, this, [this, lyrics, key] {
            lyrics->deleteLater();
            const QJsonArray lines = findKey(QJsonDocument::fromJson(lyrics->readAll()).object(), "timedLyricsData").toArray();
            const bool timed = std::all_of(lines.begin(), lines.end(), [](const QJsonValue &l) { return l["cueRange"].isObject(); });
            QString body;
            for (const QJsonValue l : lines) {
                const QString text = l["lyricLine"].toString().remove(QRegularExpression("[♪♫]+")).simplified();
                if (text.isEmpty())
                    continue;
                const qint64 ms = l["cueRange"]["startTimeMilliseconds"].toString().toLongLong();
                body += (timed ? QString::asprintf("[%02lld:%02lld.%02lld]", ms / 60000, ms / 1000 % 60, ms / 10 % 100) : QString()) + text + '\n';
            }
            if (!body.isEmpty())
                provide(key, body, timed, "ytmusic");
        });
    });
}

void Lyrics::updateCurrent()
{
    if (!m_synced || m_times.isEmpty())
        return;
    const double pos = Player::instance()->position() + 0.25;
    const int idx = int(std::upper_bound(m_times.begin(), m_times.end(), pos) - m_times.begin()) - 1;
    if (idx != m_current) {
        m_current = idx;
        emit currentChanged();
    }
}
