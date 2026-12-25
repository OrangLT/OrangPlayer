#include "Downloads.h"
#include "Library.h"
#include "Search.h"
#include "Tracks.h"
#include <QDir>
#include <QFile>
#include <QNetworkAccessManager>
#include <QNetworkReply>
#include <QRegularExpression>
#include <QSettings>
#include <QUrl>

Downloads *Downloads::s_instance = nullptr;

Downloads *Downloads::create(QQmlEngine *, QJSEngine *)
{
    QJSEngine::setObjectOwnership(s_instance, QJSEngine::CppOwnership);
    return s_instance;
}

static QString downloadSource(const QVariantMap &t)
{
    const QString src = t.value("source").toString();
    if (src == "youtube" || src == "ytmusic")
        return "https://www.youtube.com/watch?v=" + t.value("id").toString();
    if (src == "soundcloud" || src == "url")
        return t.value("url").toString();
    if (src == "spotify")
        return "https://www.youtube.com/watch?v=" + t.value("match").toString();
    return {};
}

static const QStringList audioFormats{"mp3", "flac", "m4a", "wav"}, videoFormats{"mp4", "mkv"};

static QString fileName(QString s, const QString &fallback)
{
    s.replace(QRegularExpression(R"([/\\:*?"<>|\x00-\x1f])"), "_");
    s = s.simplified().left(120);
    if (s.isEmpty() || s.startsWith('.'))
        s = fallback;
    return s.replace('%', "%%");
}

Downloads::Downloads(QObject *parent) : QObject(parent), m_net(new QNetworkAccessManager(this))
{
    s_instance = this;
    QSettings settings;
    m_folder = Tracks::downloadFolder();
    m_autoLiked = settings.value("downloads/autoLiked", false).toBool();
    m_audioFormat = settings.value("downloads/audioFormat", "mp3").toString();
    m_videoFormat = settings.value("downloads/videoFormat", "mp4").toString();
    if (!audioFormats.contains(m_audioFormat))
        m_audioFormat = "mp3";
    if (!videoFormats.contains(m_videoFormat))
        m_videoFormat = "mp4";
    connect(Library::instance(), &Library::likeToggled, this, [this](const QVariantMap &t, bool liked) {
        if (m_autoLiked && liked && canDownload(t))
            add(t);
    });
}

QVariantList Downloads::items() const
{
    QVariantList out;
    for (const Item &i : m_items)
        out << QVariantMap{{"key", i.key}, {"title", i.track.value("title")}, {"artist", i.track.value("artist")},
                           {"art", i.track.value("art")}, {"source", i.track.value("source")}, {"state", i.state},
                           {"progress", i.progress}, {"error", i.error}, {"video", i.video}, {"track", i.track}};
    return out;
}

int Downloads::active() const
{
    return int(std::count_if(m_items.begin(), m_items.end(), [](const Item &i) { return i.state == "queued" || i.state == "downloading"; }));
}

void Downloads::setFolder(const QString &pathOrUrl)
{
    const QString path = pathOrUrl.startsWith("file:") ? QUrl(pathOrUrl).toLocalFile() : pathOrUrl;
    if (path.isEmpty() || path == m_folder)
        return;
    m_folder = path;
    QSettings().setValue("downloads/folder", path);
    emit settingsChanged();
}

void Downloads::setAutoLiked(bool on)
{
    if (on == m_autoLiked)
        return;
    m_autoLiked = on;
    QSettings().setValue("downloads/autoLiked", on);
    emit settingsChanged();
}

void Downloads::setAudioFormat(const QString &format)
{
    if (format == m_audioFormat || !audioFormats.contains(format))
        return;
    m_audioFormat = format;
    QSettings().setValue("downloads/audioFormat", format);
    emit settingsChanged();
}

void Downloads::setVideoFormat(const QString &format)
{
    if (format == m_videoFormat || !videoFormats.contains(format))
        return;
    m_videoFormat = format;
    QSettings().setValue("downloads/videoFormat", format);
    emit settingsChanged();
}

bool Downloads::canDownload(const QVariantMap &track) const
{
    return !downloadSource(track).isEmpty();
}

Downloads::Item *Downloads::find(const QString &key)
{
    for (Item &i : m_items)
        if (i.key == key)
            return &i;
    return nullptr;
}

QString Downloads::state(const QString &key) const
{
    for (const Item &i : m_items)
        if (i.key == key)
            return i.state;
    return Library::instance()->localCopy(key).isEmpty() ? QString() : QStringLiteral("done");
}

void Downloads::add(const QVariantMap &track, bool video)
{
    const QString key = Tracks::key(track);
    if (!canDownload(track) || !Library::instance()->localCopy(key).isEmpty())
        return;
    if (Item *existing = find(key)) {
        if (existing->state != "failed")
            return;
        m_items.removeIf([&](const Item &i) { return i.key == key; });
    }
    Item item;
    item.track = track;
    item.key = key;
    item.state = "queued";
    item.video = video && track.value("source") == "youtube";
    m_items << item;
    emit itemsChanged();
    pump();
}

void Downloads::addAll(const QVariantList &tracks)
{
    for (const auto &t : tracks)
        add(t.toMap());
}

void Downloads::cancel(const QString &key)
{
    if (Item *i = find(key); i && i->proc) {
        i->proc->disconnect(this);
        i->proc->kill();
        i->proc->deleteLater();
    }
    m_items.removeIf([&](const Item &i) { return i.key == key; });
    emit itemsChanged();
    pump();
}

void Downloads::clearFinished()
{
    m_items.removeIf([](const Item &i) { return i.state == "done" || i.state == "failed"; });
    emit itemsChanged();
}

void Downloads::removeCopy(const QVariantMap &track)
{
    const QString key = Tracks::key(track);
    if (const QString path = Library::instance()->localCopy(key); !path.isEmpty())
        QFile::remove(path);
    Library::instance()->setLocalPath(key, {});
    m_items.removeIf([&](const Item &i) { return i.key == key; });
    emit itemsChanged();
}

void Downloads::pump()
{
    int running = 0;
    for (const Item &i : std::as_const(m_items))
        running += i.state == "downloading";
    for (Item &i : m_items) {
        if (running >= 2)
            break;
        if (i.state == "queued") {
            start(i);
            ++running;
        }
    }
}

void Downloads::start(Item &item)
{
    const QVariantMap &t = item.track;
    if (t.value("source") == "spotify" && t.value("match").toString().isEmpty()) {
        item.state = "downloading";
        emit itemsChanged();
        Search::instance()->match(t, this, [this, key = item.key](const QString &id) {
            Item *i = find(key);
            if (!i)
                return;
            if (id.isEmpty()) {
                i->error = tr("No matching song on YouTube");
                return finish(key, 1);
            }
            i->track["match"] = id;
            start(*i);
        });
        return;
    }
    const QString artist = fileName(t.value("artist").toString(), "Unknown artist");
    const QString title = fileName(t.value("title").toString(), t.value("id").toString());
    QDir().mkpath(m_folder);
    QStringList args{"--no-playlist", "--newline", "--no-warnings", "--progress", "--no-mtime",
                     "--progress-template", "download:%(progress._percent_str)s",
                     "--print", "after_move:filepath",
                     "-o", QString(m_folder).replace('%', "%%") + '/' + artist + '/' + artist + " - " + title + ".%(ext)s"};
    if (item.video) {
        args << "-f" << "bv*[height<=1080]+ba/b" << "--merge-output-format" << m_videoFormat;
        // other codecs in an mp4 trip up older players
        if (m_videoFormat == "mp4")
            args << "-S" << "vcodec:h264,acodec:aac";
    } else {
        args << "-f" << (m_audioFormat == "m4a" ? "bestaudio[ext=m4a]/bestaudio/best" : "bestaudio/best")
             << "-x" << "--audio-format" << m_audioFormat << "--audio-quality" << "0";
        if (t.value("source") != "soundcloud" && t.value("source") != "url")
            args << "--sponsorblock-remove" << "music_offtopic";
    }
    args << downloadSource(t);

    item.state = "downloading";
    item.progress = 0;
    auto *proc = new QProcess(this);
    item.proc = proc;
    const QString key = item.key;
    connect(proc, &QProcess::readyReadStandardOutput, this, [this, proc, key] {
        Item *i = find(key);
        while (proc->canReadLine()) {
            const QString line = QString::fromUtf8(proc->readLine()).trimmed();
            if (!i)
                continue;
            if (line.startsWith("download:"))
                i->progress = line.mid(9).remove('%').trimmed().toDouble() / 100.0;
            else if (QDir::isAbsolutePath(QDir::fromNativeSeparators(line)))
                i->path = QDir::fromNativeSeparators(line);
        }
        emit itemsChanged();
    });
    connect(proc, &QProcess::finished, this, [this, proc, key](int code) {
        if (Item *i = find(key))
            i->error = QString::fromUtf8(proc->readAllStandardError()).trimmed().section('\n', -1);
        proc->deleteLater();
        finish(key, code);
    });
    proc->start(Tracks::ytdlp(), args);
    emit itemsChanged();
}

void Downloads::finish(const QString &key, int exitCode)
{
    Item *i = find(key);
    if (!i)
        return;
    if (exitCode != 0 || i->path.isEmpty() || !QFileInfo::exists(i->path)) {
        i->state = "failed";
        if (i->error.isEmpty())
            i->error = tr("yt-dlp stopped with code %1").arg(exitCode);
        emit itemsChanged();
        pump();
        return;
    }
    if (i->video) {
        tag(key);
        return;
    }
    const QString art = i->track.value("art").toString();
    if (art.startsWith("http")) {
        QNetworkReply *reply = m_net->get(QNetworkRequest(QUrl(art)));
        connect(reply, &QNetworkReply::finished, this, [this, reply, key] {
            reply->deleteLater();
            if (Item *i = find(key)) {
                const QByteArray cover = reply->error() == QNetworkReply::NoError ? reply->readAll() : QByteArray();
                const QString mime = reply->header(QNetworkRequest::ContentTypeHeader).toString();
                Library::writeTags(i->path, i->track, cover, mime.startsWith("image/") ? mime : QString());
            }
            tag(key);
        });
        return;
    }
    QByteArray cover;
    if (QFile f(QUrl(art).toLocalFile()); art.startsWith("file:") && f.open(QIODevice::ReadOnly))
        cover = f.readAll();
    Library::writeTags(i->path, i->track, cover, art.endsWith(".png") ? "image/png" : "image/jpeg");
    tag(key);
}

void Downloads::tag(const QString &key)
{
    Item *i = find(key);
    if (!i)
        return;
    QVariantMap t = i->track;
    if (t.value("source") == "spotify")
        t["offlineMatch"] = true;
    Library::instance()->saveTrack(t);
    Library::instance()->setLocalPath(key, i->path);
    i->state = "done";
    i->progress = 1;
    emit itemsChanged();
    pump();
}
