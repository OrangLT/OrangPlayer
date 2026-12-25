#include "Search.h"
#include "Library.h"
#include "Tracks.h"
#include <QJsonArray>
#include <QMetaMethod>
#include <QJsonDocument>
#include <QJsonObject>
#include <QNetworkAccessManager>
#include <QNetworkReply>
#include <QRegularExpression>
#include <QSet>

Search *Search::s_instance = nullptr;

Search *Search::create(QQmlEngine *, QJSEngine *)
{
    QJSEngine::setObjectOwnership(s_instance, QJSEngine::CppOwnership);
    return s_instance;
}

Search::Search(QObject *parent) : QObject(parent), m_net(new QNetworkAccessManager(this))
{
    s_instance = this;
}

void Search::run(const QString &raw, const QStringList &wanted)
{
    const QString query = raw.simplified();
    for (auto &p : m_procs)
        if (p)
            p->kill();
    m_procs.clear();
    m_query = query;
    m_results.clear();
    m_errors.clear();
    m_pending.clear();
    if (query.isEmpty()) {
        emit resultsChanged();
        return;
    }
    const QStringList sources = wanted.isEmpty() ? QStringList{"local", "spotify", "ytmusic", "youtube", "soundcloud"} : wanted;
    if (sources.contains("local"))
        m_results["local"] = Library::instance()->localTracks(query);
    const bool spotify = sources.contains("spotify") && isSignalConnected(QMetaMethod::fromSignal(&Search::spotifyWanted));
    for (const QString &s : {"spotify", "ytmusic", "youtube", "soundcloud"})
        if (sources.contains(s) && (s != "spotify" || spotify))
            m_pending << s;
    emit resultsChanged();

    if (sources.contains("ytmusic"))
        ytmusic();
    if (sources.contains("youtube"))
        ytdlp("youtube", {"--flat-playlist", "-J", "ytsearch25:" + query});
    if (sources.contains("soundcloud"))
        ytdlp("soundcloud", {"--flat-playlist", "-J", "scsearch25:" + query});
    if (spotify)
        emit spotifyWanted(query);
}

void Search::provide(const QString &query, const QString &source, const QVariantList &tracks, const QString &error)
{
    if (query != m_query || !m_pending.contains(source))
        return;
    m_pending.removeAll(source);
    m_results[source] = tracks;
    if (!error.isEmpty())
        m_errors[source] = error;
    emit resultsChanged();
}

void Search::ytdlp(const QString &source, const QStringList &args)
{
    auto *proc = new QProcess(this);
    m_procs << proc;
    const QString query = m_query;
    connect(proc, &QProcess::finished, this, [this, proc, source, query](int code) {
        proc->deleteLater();
        QVariantList tracks;
        const auto doc = QJsonDocument::fromJson(proc->readAllStandardOutput()).object();
        for (const auto &e : doc["entries"].toArray())
            tracks << Tracks::fromYtdlp(e.toObject().toVariantMap());
        QString error;
        if (code != 0 && tracks.isEmpty())
            error = QString::fromUtf8(proc->readAllStandardError()).section("ERROR:", -1).trimmed().left(200);
        provide(query, source, tracks, error);
    });
    proc->start(Tracks::ytdlp(), QStringList{"--no-warnings"} + args);
}

void Search::ytmusic()
{
    const QString query = m_query;
    ytmusicSongs(query, [this, query](const QVariantList &tracks, const QString &error) { provide(query, "ytmusic", tracks, error); });
}

void Search::match(const QVariantMap &t, QObject *context, const std::function<void(const QString &)> &done)
{
    auto finish = [guard = QPointer<QObject>(context), done](const QString &id) {
        if (guard)
            done(id);
    };
    const QString name = t.value("artist").toString().section(", ", 0, 0) + " - " + t.value("title").toString();
    auto byName = [this, t, name, finish] {
        ytmusicSongs(name, [this, t, name, finish](const QVariantList &songs, const QString &) {
            if (const QString id = Tracks::bestMatch(t, songs, 10); !id.isEmpty())
                return finish(id);
            auto *proc = new QProcess(this);
            connect(proc, &QProcess::finished, this, [proc, t, finish] {
                proc->deleteLater();
                QVariantList videos;
                for (const auto &e : QJsonDocument::fromJson(proc->readAllStandardOutput()).object()["entries"].toArray())
                    videos << Tracks::fromYtdlp(e.toObject().toVariantMap());
                finish(Tracks::bestMatch(t, videos, 45));
            });
            proc->start(Tracks::ytdlp(), {"--no-warnings", "--flat-playlist", "-J", "ytsearch10:" + name});
        });
    };
    if (t.value("isrc").toString().isEmpty())
        return byName();
    // yt music may spell the artist another way (Kino, Кино)
    QVariantMap anyArtist = t;
    anyArtist.remove("artist");
    ytmusicSongs(t.value("isrc").toString(), [anyArtist, byName, finish](const QVariantList &songs, const QString &) {
        const QString id = Tracks::bestMatch(anyArtist, songs, 10);
        id.isEmpty() ? byName() : finish(id);
    });
}

void Search::radio(const QVariantMap &seed, const QVariantList &exclude, const std::function<void(const QVariantList &)> &done)
{
    QSet<QString> skip;
    for (const auto &v : exclude + QVariantList{seed})
        skip << v.toMap().value("id").toString();
    auto fetch = [this, skip, done](const QString &videoId) {
        if (videoId.isEmpty())
            return done({});
        QNetworkRequest req(QUrl("https://music.youtube.com/youtubei/v1/next?prettyPrint=false"));
        req.setHeader(QNetworkRequest::ContentTypeHeader, "application/json");
        req.setRawHeader("Origin", "https://music.youtube.com");
        req.setHeader(QNetworkRequest::UserAgentHeader, "Mozilla/5.0 (X11; Linux x86_64) Gecko/20100101 Firefox/140.0");
        req.setTransferTimeout(12000);
        const QJsonObject body{
            {"context", QJsonObject{{"client", QJsonObject{{"clientName", "WEB_REMIX"}, {"clientVersion", "1.20260923.01.00"}, {"hl", "en"}}}}},
            {"videoId", videoId},
            // RDAMVM is the song radio yt music plays after it
            {"playlistId", "RDAMVM" + videoId},
            {"isAudioOnly", true},
        };
        auto *reply = m_net->post(req, QJsonDocument(body).toJson(QJsonDocument::Compact));
        connect(reply, &QNetworkReply::finished, this, [reply, skip, done] {
            reply->deleteLater();
            const QJsonObject root = QJsonDocument::fromJson(reply->readAll()).object();
            const auto items = root["contents"]["singleColumnMusicWatchNextResultsRenderer"]["tabbedRenderer"]["watchNextTabbedResultsRenderer"]
                               ["tabs"][0]["tabRenderer"]["content"]["musicQueueRenderer"]["content"]["playlistPanelRenderer"]["contents"].toArray();
            static const QRegularExpression time(R"(^(?:(\d+):)?(\d+):(\d\d)$)");
            QVariantList tracks;
            for (const auto &item : items) {
                const QJsonObject r = item.toObject().value("playlistPanelVideoRenderer").toObject();
                const QString id = r["videoId"].toString();
                if (id.isEmpty() || skip.contains(id))
                    continue;
                QVariantMap t{{"source", "ytmusic"}, {"id", id}, {"title", r["title"]["runs"].toArray().at(0)["text"].toString()}};
                QStringList artists;
                for (const QJsonValue run : r["longBylineText"]["runs"].toArray()) {
                    const QString page = run["navigationEndpoint"]["browseEndpoint"]["browseEndpointContextSupportedConfigs"]
                                         ["browseEndpointContextMusicConfig"]["pageType"].toString();
                    if (page == "MUSIC_PAGE_TYPE_ARTIST")
                        artists << run["text"].toString();
                    else if (page == "MUSIC_PAGE_TYPE_ALBUM")
                        t["album"] = run["text"].toString();
                }
                if (artists.isEmpty())
                    artists << r["longBylineText"]["runs"][0]["text"].toString();
                t["artist"] = artists.join(", ");
                if (const auto m = time.match(r["lengthText"]["runs"][0]["text"].toString()); m.hasMatch())
                    t["duration"] = m.captured(1).toInt() * 3600 + m.captured(2).toInt() * 60 + m.captured(3).toInt();
                const auto thumbs = r["thumbnail"]["thumbnails"].toArray();
                if (!thumbs.isEmpty())
                    t["art"] = thumbs.last()["url"].toString().replace(QRegularExpression("=w\\d+-h\\d+.*$"), "=w544-h544-l90-rj");
                tracks << t;
            }
            done(tracks);
        });
    };
    const QString src = seed.value("source").toString();
    if (src == "youtube" || src == "ytmusic")
        fetch(seed.value("id").toString());
    else
        match(seed, this, fetch);
}

void Search::ytmusicSongs(const QString &query, const std::function<void(const QVariantList &, const QString &)> &done)
{
    QNetworkRequest req(QUrl("https://music.youtube.com/youtubei/v1/search?prettyPrint=false"));
    req.setHeader(QNetworkRequest::ContentTypeHeader, "application/json");
    req.setRawHeader("Origin", "https://music.youtube.com");
    req.setHeader(QNetworkRequest::UserAgentHeader, "Mozilla/5.0 (X11; Linux x86_64) Gecko/20100101 Firefox/140.0");
    req.setTransferTimeout(12000);
    const QJsonObject body{
        {"context", QJsonObject{{"client", QJsonObject{{"clientName", "WEB_REMIX"}, {"clientVersion", "1.20260923.01.00"}, {"hl", "en"}}}}},
        {"query", query},
        // yt music "songs" filter
        {"params", "EgWKAQIIAUICCAFqDBAOEAoQAxAEEAkQBQ=="},
    };
    auto *reply = m_net->post(req, QJsonDocument(body).toJson(QJsonDocument::Compact));
    connect(reply, &QNetworkReply::finished, this, [reply, done] {
        reply->deleteLater();
        const QJsonObject root = QJsonDocument::fromJson(reply->readAll()).object();
        QVariantList tracks;
        const auto tabs = root["contents"]["tabbedSearchResultsRenderer"]["tabs"].toArray();
        const auto sections = tabs.isEmpty() ? QJsonArray() : tabs[0]["tabRenderer"]["content"]["sectionListRenderer"]["contents"].toArray();
        static const QRegularExpression time(R"(^(?:(\d+):)?(\d+):(\d\d)$)");
        for (const auto &section : sections) {
            for (const auto &item : section.toObject().value("musicShelfRenderer")["contents"].toArray()) {
                const QJsonObject r = item.toObject().value("musicResponsiveListItemRenderer").toObject();
                const QString id = r["playlistItemData"]["videoId"].toString();
                const auto columns = r["flexColumns"].toArray();
                if (id.isEmpty() || columns.size() < 2)
                    continue;
                auto text = [&](int i) {
                    QString s;
                    for (const auto &run : columns[i]["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"].toArray())
                        s += run.toObject().value("text").toString();
                    return s;
                };
                QVariantMap t{{"source", "ytmusic"}, {"id", id}, {"title", text(0)}};
                QStringList meta = text(1).split(QStringLiteral(" • "));
                if (!meta.isEmpty()) {
                    if (const auto m = time.match(meta.last()); m.hasMatch()) {
                        t["duration"] = m.captured(1).toInt() * 3600 + m.captured(2).toInt() * 60 + m.captured(3).toInt();
                        meta.removeLast();
                    }
                }
                if (!meta.isEmpty())
                    t["artist"] = meta.takeFirst();
                if (!meta.isEmpty())
                    t["album"] = meta.takeFirst();
                const auto thumbs = r["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"].toArray();
                if (!thumbs.isEmpty())
                    t["art"] = thumbs.last()["url"].toString().replace(QRegularExpression("=w\\d+-h\\d+.*$"), "=w544-h544-l90-rj");
                tracks << t;
            }
        }
        done(tracks, reply->error() != QNetworkReply::NoError ? reply->errorString() : QString());
    });
}

void Search::inspect(const QString &url)
{
    if (m_inspect)
        m_inspect->kill();
    auto *proc = new QProcess(this);
    m_inspect = proc;
    connect(proc, &QProcess::finished, this, [this, proc, url] {
        proc->deleteLater();
        if (m_inspect != proc)
            return;
        const QVariantMap doc = QJsonDocument::fromJson(proc->readAllStandardOutput()).object().toVariantMap();
        emit inspected(url, doc.isEmpty() ? QVariantMap() : Tracks::fromYtdlp(doc));
    });
    proc->start(Tracks::ytdlp(), {"--no-warnings", "--no-playlist", "-J", url});
}

void Search::resolveLink(const QString &url)
{
    auto *proc = new QProcess(this);
    QStringList args{"--no-warnings", "-J"};
    if (!url.contains("soundcloud.com"))
        args << "--flat-playlist";
    connect(proc, &QProcess::finished, this, [this, proc, url](int code) {
        proc->deleteLater();
        const QVariantMap doc = QJsonDocument::fromJson(proc->readAllStandardOutput()).object().toVariantMap();
        QVariantList tracks;
        const QVariantList entries = doc.contains("entries") ? doc["entries"].toList() : QVariantList{doc};
        for (const auto &e : entries) {
            QVariantMap entry = e.toMap();
            if (entry.isEmpty())
                continue;
            if (!entry.contains("ie_key") && !entry.contains("extractor_key"))
                entry["ie_key"] = doc.value("extractor_key");
            tracks << Tracks::fromYtdlp(entry);
        }
        if (code != 0 || tracks.isEmpty())
            emit linkFailed(url, QString::fromUtf8(proc->readAllStandardError()).section("ERROR:", -1).trimmed().left(200));
        else
            emit linkResolved(url, doc.value("title").toString(), tracks);
    });
    proc->start(Tracks::ytdlp(), args << url);
}
