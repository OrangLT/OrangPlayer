#include "Library.h"
#include "Player.h"
#include "Tracks.h"
#include <QCryptographicHash>
#include <QDateTime>
#include <QDir>
#include <QDirIterator>
#include <QFileSystemWatcher>
#include <QFutureWatcher>
#include <QImage>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QRegularExpression>
#include <QSaveFile>
#include <QSettings>
#include <QSqlError>
#include <QSqlRecord>
#include <QSqlQuery>
#include <QStandardPaths>
#include <QTimer>
#include <QUrl>
#include <QtConcurrent>
#include <taglib/fileref.h>
#include <taglib/tpropertymap.h>
#include <taglib/tvariant.h>
#include <algorithm>

Library *Library::s_instance = nullptr;

Library *Library::create(QQmlEngine *, QJSEngine *)
{
    QJSEngine::setObjectOwnership(s_instance, QJSEngine::CppOwnership);
    return s_instance;
}

namespace {
qint64 now() { return QDateTime::currentSecsSinceEpoch(); }

QString dataDir()
{
    const QString d = QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/orangplayer";
    QDir().mkpath(d);
    return d;
}

QString artDir()
{
    const QString d = QStandardPaths::writableLocation(QStandardPaths::GenericCacheLocation) + "/orangplayer/art";
    QDir().mkpath(d);
    return d;
}

QSqlQuery exec(const QString &sql, const QVariantList &binds = {})
{
    QSqlQuery q;
    q.prepare(sql);
    for (const auto &b : binds)
        q.addBindValue(b);
    if (!q.exec())
        qWarning().noquote() << "SQL failed:" << q.lastError().text() << sql;
    return q;
}

QVariantMap fromJson(const QVariant &json)
{
    return QJsonDocument::fromJson(json.toByteArray()).object().toVariantMap();
}

QVariantMap readFile(const QString &path, const QString &artCache)
{
    const QFileInfo fi(path);
    QVariantMap t{{"source", "local"}, {"id", path}, {"path", path}, {"title", fi.completeBaseName()},
                  {"mtime", fi.lastModified().toSecsSinceEpoch()}};
    TagLib::FileRef f(TAGLIB_PATH(path));
    QByteArray picture;
    QString pictureType;
    if (!f.isNull()) {
        const TagLib::PropertyMap props = f.properties();
        auto get = [&](const char *k) {
            auto it = props.find(k);
            return it != props.end() && !it->second.isEmpty() ? QString::fromStdString(it->second.front().to8Bit(true)).trimmed() : QString();
        };
        if (const QString title = get("TITLE"); !title.isEmpty())
            t["title"] = title;
        for (const auto &[key, tag] : {std::pair{"artist", "ARTIST"}, {"album", "ALBUM"}, {"albumArtist", "ALBUMARTIST"},
                                       {"genre", "GENRE"}, {"isrc", "ISRC"}})
            if (const QString v = get(tag); !v.isEmpty())
                t[key] = v;
        if (const int n = get("TRACKNUMBER").section('/', 0, 0).toInt())
            t["trackNo"] = n;
        if (const int n = get("DISCNUMBER").section('/', 0, 0).toInt())
            t["discNo"] = n;
        if (const int y = get("DATE").left(4).toInt())
            t["year"] = y;
        if (auto *ap = f.audioProperties())
            t["duration"] = ap->lengthInMilliseconds() / 1000.0;
        const auto pics = f.complexProperties("PICTURE");
        if (!pics.isEmpty()) {
            const auto pic = pics.front();
            const auto data = pic["data"].toByteVector();
            picture = QByteArray(data.data(), int(data.size()));
            pictureType = QString::fromStdString(pic["mimeType"].toString().to8Bit(true));
        }
    }
    if (t.value("album").toString().isEmpty()) {
        t["album"] = fi.dir().dirName();
        t["albumFromFolder"] = true;
    }
    if (!picture.isEmpty()) {
        const QString album = t.value("album").toString();
        const QString owner = t.value("albumArtist", t.value("artist")).toString();
        const QByteArray id = album.isEmpty() ? path.toUtf8() : (owner + '|' + album).toUtf8();
        const QString file = artCache + '/' + QCryptographicHash::hash(id, QCryptographicHash::Sha1).toHex()
                             + (pictureType.contains("png") ? ".png" : ".jpg");
        if (!QFileInfo::exists(file)) {
            QSaveFile out(file);
            if (out.open(QIODevice::WriteOnly)) {
                out.write(picture);
                out.commit();
            }
        }
        t["art"] = QUrl::fromLocalFile(file).toString();
    } else {
        for (const char *name : {"cover.jpg", "folder.jpg", "front.jpg", "cover.png", "folder.png", "AlbumArt.jpg", "Cover.jpg", "Folder.jpg"}) {
            const QString candidate = fi.absolutePath() + '/' + name;
            if (QFileInfo::exists(candidate)) {
                t["art"] = QUrl::fromLocalFile(candidate).toString();
                break;
            }
        }
    }
    return t;
}

struct ScanResult {
    QList<QVariantMap> changed;
    QStringList removed, dirs;
};

ScanResult scan(const QStringList &folders, const QHash<QString, qint64> &known, const QString &artCache)
{
    ScanResult r;
    QSet<QString> seen;
    const QString downloads = Tracks::downloadFolder() + '/';
    for (const QString &folder : folders) {
        r.dirs << folder;
        QDirIterator it(folder, QDir::Files | QDir::Dirs | QDir::NoDotAndDotDot, QDirIterator::Subdirectories | QDirIterator::FollowSymlinks);
        while (it.hasNext()) {
            const QString path = it.next();
            const QFileInfo fi = it.fileInfo();
            if (path.startsWith(downloads))
                continue;
            if (fi.isDir()) {
                r.dirs << path;
                continue;
            }
            if (!Tracks::isMediaFile(path) || seen.contains(path))
                continue;
            seen.insert(path);
            if (known.value(path, -1) != fi.lastModified().toSecsSinceEpoch())
                r.changed << readFile(path, artCache);
        }
    }
    for (auto it = known.begin(); it != known.end(); ++it)
        if (!seen.contains(it.key()))
            r.removed << it.key();
    return r;
}

}

Library::Library(QObject *parent) : QObject(parent)
{
    s_instance = this;
    openDatabase();

    QSettings settings;
    if (settings.contains("library/folders")) {
        m_folders = settings.value("library/folders").toStringList();
    } else if (const QString music = QStandardPaths::writableLocation(QStandardPaths::MusicLocation); QFileInfo(music).isDir()) {
        m_folders = {music};
    }

    auto q = exec("SELECT key FROM tracks WHERE liked_at IS NOT NULL");
    while (q.next())
        m_liked.insert(q.value(0).toString());
    auto lists = exec("SELECT list, image, track_order FROM lists");
    while (lists.next()) {
        if (!lists.value(1).toString().isEmpty())
            m_listImages[lists.value(0).toString()] = lists.value(1).toString();
        if (!lists.value(2).toString().isEmpty())
            m_listOrders[lists.value(0).toString()] = lists.value(2).toString().split('\n');
    }
    loadPlaylists();

    if (auto *player = Player::instance()) {
        connect(player, &Player::trackChanged, this, [this, player] {
            static QString last;
            const QVariantMap t = player->track();
            const QString key = Tracks::key(t);
            if (!t.isEmpty() && key != last) {
                last = key;
                addHistory(t);
            }
        });
    }
    QTimer::singleShot(0, this, &Library::rescan);
}

void Library::openDatabase()
{
    auto db = QSqlDatabase::addDatabase("QSQLITE");
    db.setDatabaseName(dataDir() + "/library.db");
    if (!db.open())
        qFatal("Can't open the library database: %s", qPrintable(db.lastError().text()));
    exec("PRAGMA journal_mode=WAL");
    exec(R"(CREATE TABLE IF NOT EXISTS tracks(
        key TEXT PRIMARY KEY, source TEXT, title TEXT, artist TEXT, album TEXT, album_artist TEXT,
        track_no INT, disc_no INT, year INT, duration REAL, path TEXT, art TEXT, mtime INT,
        in_library INT DEFAULT 0, added_at INT, liked_at INT, data TEXT))");
    exec("CREATE INDEX IF NOT EXISTS tracks_lib ON tracks(in_library, album_artist, album)");
    exec(R"(CREATE TABLE IF NOT EXISTS playlists(
        id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT, created_at INT, updated_at INT, pinned INT DEFAULT 0))");
    exec("CREATE TABLE IF NOT EXISTS playlist_items(playlist_id INT, pos INT, track_key TEXT, added_at INT)");
    exec("CREATE INDEX IF NOT EXISTS items_pl ON playlist_items(playlist_id, pos)");
    exec("CREATE TABLE IF NOT EXISTS history(track_key TEXT, played_at INT)");
    exec("CREATE TABLE IF NOT EXISTS lyrics(track_key TEXT PRIMARY KEY, body TEXT, synced INT, source TEXT, fetched_at INT)");
    exec("CREATE TABLE IF NOT EXISTS lists(list TEXT PRIMARY KEY, image TEXT, track_order TEXT)");
}

void Library::addFolder(const QString &pathOrUrl)
{
    const QString path = QDir::cleanPath(pathOrUrl.startsWith("file:") ? QUrl(pathOrUrl).toLocalFile() : pathOrUrl);
    if (path.isEmpty() || m_folders.contains(path) || !QFileInfo(path).isDir())
        return;
    m_folders << path;
    QSettings().setValue("library/folders", m_folders);
    emit foldersChanged();
    rescan();
}

void Library::removeFolder(const QString &path)
{
    if (!m_folders.removeOne(path))
        return;
    QSettings().setValue("library/folders", m_folders);
    emit foldersChanged();
    rescan();
}

void Library::rescan()
{
    if (m_scanning) {
        m_rescanQueued = true;
        return;
    }
    m_scanning = true;
    emit scanningChanged();

    QHash<QString, qint64> known;
    auto q = exec("SELECT path, mtime FROM tracks WHERE in_library = 1");
    while (q.next())
        known.insert(q.value(0).toString(), q.value(1).toLongLong());

    auto *watcher = new QFutureWatcher<ScanResult>(this);
    connect(watcher, &QFutureWatcher<ScanResult>::finished, this, [this, watcher] {
        watcher->deleteLater();
        const ScanResult r = watcher->result();
        QSqlDatabase::database().transaction();
        for (const QVariantMap &t : r.changed) {
            saveTrack(t);
            exec("UPDATE tracks SET in_library = 1, mtime = ? WHERE key = ?", {t["mtime"], Tracks::key(t)});
        }
        for (const QString &path : r.removed)
            exec("UPDATE tracks SET in_library = 0 WHERE key = ?", {"local:" + path});
        QSqlDatabase::database().commit();

        static QFileSystemWatcher *fsWatcher = nullptr;
        static QTimer *debounce = nullptr;
        if (!fsWatcher) {
            fsWatcher = new QFileSystemWatcher(this);
            debounce = new QTimer(this);
            debounce->setSingleShot(true);
            debounce->setInterval(3000);
            connect(debounce, &QTimer::timeout, this, &Library::rescan);
            connect(fsWatcher, &QFileSystemWatcher::directoryChanged, debounce, qOverload<>(&QTimer::start));
        }
        if (!fsWatcher->directories().isEmpty())
            fsWatcher->removePaths(fsWatcher->directories());
        if (!r.dirs.isEmpty())
            fsWatcher->addPaths(r.dirs.mid(0, 4000));

        m_scanning = false;
        emit scanningChanged();
        if (!r.changed.isEmpty() || !r.removed.isEmpty()) {
            ++m_revision;
            emit changed();
            loadPlaylists();
        }
        if (m_rescanQueued) {
            m_rescanQueued = false;
            rescan();
        }
    });
    watcher->setFuture(QtConcurrent::run(scan, m_folders, known, artDir()));
}

QVariantList Library::tracksFromQuery(const QString &sql, const QVariantList &binds) const
{
    QVariantList out;
    auto q = exec(sql, binds);
    while (q.next()) {
        QVariantMap t = fromJson(q.value(0));
        if (q.record().count() > 1)
            t["position"] = q.value(1);
        out << t;
    }
    return out;
}

#define KEPT "(in_library = 1 OR liked_at IS NOT NULL OR json_extract(data, '$.localPath') IS NOT NULL OR key IN (SELECT track_key FROM history))"

static const char *localOrder = " ORDER BY COALESCE(NULLIF(album_artist, ''), artist) COLLATE NOCASE, album COLLATE NOCASE, disc_no, track_no, title COLLATE NOCASE";

QVariantList Library::localTracks(const QString &query, bool everything, const QString &sort, bool reverse, const QStringList &sources) const
{
    static const QHash<QString, QPair<QString, bool>> sorts{
        {"title", {"title COLLATE NOCASE", false}}, {"length", {"NULLIF(duration, 0)", true}},
        {"plays", {"h.plays", true}}, {"first", {"h.first_at", true}}, {"last", {"h.last_at", true}}, {"added", {"added_at", true}}};
    QString sql = "SELECT data FROM tracks";
    if (sort == "plays" || sort == "first" || sort == "last")
        sql += " LEFT JOIN (SELECT track_key, COUNT(*) AS plays, MIN(played_at) AS first_at, MAX(played_at) AS last_at"
               " FROM history GROUP BY track_key) h ON h.track_key = key";
    sql += " WHERE " + QString(everything ? KEPT : "in_library = 1");
    QVariantList binds;
    if (!query.trimmed().isEmpty()) {
        sql += " AND (title LIKE ? OR artist LIKE ? OR album LIKE ?)";
        const QString like = '%' + query.trimmed() + '%';
        binds = {like, like, like};
    }
    if (!sources.isEmpty()) {
        QStringList any;
        for (const QString &s : sources) {
            if (s == "downloaded")
                any << "json_extract(data, '$.localPath') IS NOT NULL";
            else if (s == "liked")
                any << "liked_at IS NOT NULL";
            else {
                any << "source = ?";
                binds << s;
            }
        }
        sql += " AND (" + any.join(" OR ") + ')';
    }
    const auto by = sorts.value(sort);
    if (!by.first.isEmpty())
        return tracksFromQuery(sql + " ORDER BY " + by.first + " IS NULL, " + by.first + (by.second != reverse ? " DESC" : "") + ", title COLLATE NOCASE", binds);
    QVariantList out = tracksFromQuery(sql + localOrder, binds);
    if (reverse)
        std::reverse(out.begin(), out.end());
    return out;
}

QVariantList Library::albums() const
{
    QVariantList out;
    auto q = exec(R"(SELECT album, COALESCE(NULLIF(album_artist, ''), artist) AS owner, COUNT(*), MAX(art), MAX(year), SUM(duration)
        FROM tracks WHERE )" KEPT R"( AND album != '' GROUP BY album COLLATE NOCASE, owner COLLATE NOCASE
        ORDER BY owner COLLATE NOCASE, year, album COLLATE NOCASE)");
    while (q.next())
        out << QVariantMap{{"album", q.value(0)}, {"artist", q.value(1)}, {"count", q.value(2)}, {"art", q.value(3)},
                           {"year", q.value(4)}, {"duration", q.value(5)}};
    return out;
}

QVariantList Library::artists() const
{
    QVariantList out;
    auto q = exec(R"(SELECT COALESCE(NULLIF(album_artist, ''), artist) AS owner, COUNT(*), MAX(art), COUNT(DISTINCT album)
        FROM tracks WHERE )" KEPT R"( AND owner != '' GROUP BY owner COLLATE NOCASE ORDER BY owner COLLATE NOCASE)");
    while (q.next())
        out << QVariantMap{{"artist", q.value(0)}, {"count", q.value(1)}, {"art", q.value(2)}, {"albums", q.value(3)}};
    return out;
}

QVariantList Library::albumTracks(const QString &album, const QString &albumArtist) const
{
    return tracksFromQuery(QString("SELECT data FROM tracks WHERE " KEPT " AND album = ? COLLATE NOCASE "
                                   "AND COALESCE(NULLIF(album_artist, ''), artist) = ? COLLATE NOCASE") + localOrder,
                           {album, albumArtist});
}

QVariantList Library::artistTracks(const QString &artist) const
{
    return tracksFromQuery(QString("SELECT data FROM tracks WHERE " KEPT " AND (artist = ? COLLATE NOCASE OR album_artist = ? COLLATE NOCASE)") + localOrder,
                           {artist, artist});
}

void Library::saveTrack(const QVariantMap &track)
{
    const QString key = Tracks::key(track);
    if (key.startsWith(':') || key.endsWith(':'))
        return;
    QVariantMap t = this->track(key);
    for (auto it = track.begin(); it != track.end(); ++it)
        if (it.value().isValid() && !(it.value().typeId() == QMetaType::QString && it.value().toString().isEmpty()))
            t[it.key()] = it.value();
    for (const char *transient : {"position", "titleFromPlayer", "liked", "remoteFailed", "tagged"})
        t.remove(transient);
    exec(R"(INSERT INTO tracks(key, source, title, artist, album, album_artist, track_no, disc_no, year, duration, path, art, added_at, data)
            VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(key) DO UPDATE SET source = excluded.source, title = excluded.title, artist = excluded.artist,
              album = excluded.album, album_artist = excluded.album_artist, track_no = excluded.track_no,
              disc_no = excluded.disc_no, year = excluded.year, duration = excluded.duration, path = excluded.path,
              art = excluded.art, data = excluded.data)",
         {key, t.value("source"), t.value("title"), t.value("artist"), t.value("album"), t.value("albumArtist"),
          t.value("trackNo"), t.value("discNo"), t.value("year"), t.value("duration"), t.value("path"), t.value("art"),
          now(), QJsonDocument(QJsonObject::fromVariantMap(t)).toJson(QJsonDocument::Compact)});
}

void Library::setLocalPath(const QString &key, const QString &path)
{
    QVariantMap t = track(key);
    if (t.isEmpty())
        return;
    if (path.isEmpty())
        t.remove("localPath");
    else
        t["localPath"] = path;
    exec("UPDATE tracks SET data = ? WHERE key = ?", {QJsonDocument(QJsonObject::fromVariantMap(t)).toJson(QJsonDocument::Compact), key});
    ++m_revision;
    emit changed();
}

QString Library::localCopy(const QString &key) const
{
    auto q = exec("SELECT json_extract(data, '$.localPath') FROM tracks WHERE key = ?", {key});
    const QString path = q.next() ? q.value(0).toString() : QString();
    return !path.isEmpty() && QFileInfo::exists(path) ? path : QString();
}

QVariantList Library::downloadedTracks() const
{
    return tracksFromQuery("SELECT data FROM tracks WHERE json_extract(data, '$.localPath') IS NOT NULL ORDER BY title COLLATE NOCASE");
}

static const std::pair<const char *, const char *> tagKeys[] = {
    {"title", "TITLE"}, {"artist", "ARTIST"}, {"album", "ALBUM"}, {"albumArtist", "ALBUMARTIST"},
    {"year", "DATE"}, {"trackNo", "TRACKNUMBER"}, {"genre", "GENRE"}};

bool Library::writeTags(const QString &path, const QVariantMap &fields, const QByteArray &cover, const QString &coverMime)
{
    TagLib::FileRef f(TAGLIB_PATH(path));
    if (f.isNull())
        return false;
    TagLib::PropertyMap props = f.properties();
    for (const auto &[field, tag] : tagKeys) {
        if (!fields.contains(field))
            continue;
        const QString v = fields.value(field).toString().trimmed();
        if (v.isEmpty() || v == "0")
            props.erase(tag);
        else
            props.replace(tag, TagLib::StringList(TagLib::String(v.toStdString(), TagLib::String::UTF8)));
    }
    f.setProperties(props);
    if (!cover.isEmpty()) {
        TagLib::VariantMap pic;
        pic["data"] = TagLib::ByteVector(cover.constData(), uint(cover.size()));
        pic["mimeType"] = TagLib::String(coverMime.isEmpty() ? "image/jpeg" : coverMime.toStdString());
        pic["pictureType"] = TagLib::String("Front Cover");
        pic["description"] = TagLib::String();
        f.setComplexProperties("PICTURE", {pic});
    }
    return f.save();
}

bool Library::editTags(const QVariantMap &track, const QVariantMap &fields)
{
    const QString key = Tracks::key(track);
    const QString path = track.value("source") == "local" ? track.value("path").toString() : localCopy(key);
    if (path.isEmpty() || !writeTags(path, fields))
        return false;
    QVariantMap t = track;
    for (auto it = fields.begin(); it != fields.end(); ++it)
        t[it.key()] = it.value();
    saveTrack(t);
    if (track.value("source") == "local")
        exec("UPDATE tracks SET mtime = ? WHERE key = ?", {QFileInfo(path).lastModified().toSecsSinceEpoch(), key});
    ++m_revision;
    emit changed();
    if (auto *player = Player::instance(); player && Tracks::key(player->track()) == key)
        player->updateTrack(fields);
    return true;
}

QVariantMap Library::fileTrack(const QString &path) const
{
    return readFile(path, artDir());
}

QVariantMap Library::track(const QString &key) const
{
    auto q = exec("SELECT data FROM tracks WHERE key = ?", {key});
    return q.next() ? fromJson(q.value(0)) : QVariantMap();
}

void Library::loadPlaylists()
{
    m_playlists.clear();
    auto q = exec(R"(SELECT p.id, p.name, p.pinned, COUNT(i.track_key), COALESCE(SUM(t.duration), 0)
        FROM playlists p LEFT JOIN playlist_items i ON i.playlist_id = p.id LEFT JOIN tracks t ON t.key = i.track_key
        GROUP BY p.id ORDER BY p.pinned DESC, p.updated_at DESC)");
    while (q.next()) {
        QVariantMap p{{"id", q.value(0)}, {"name", q.value(1)}, {"pinned", q.value(2).toBool()},
                      {"count", q.value(3)}, {"duration", q.value(4)}};
        QStringList covers;
        auto c = exec(R"(SELECT DISTINCT t.art FROM playlist_items i JOIN tracks t ON t.key = i.track_key
            WHERE i.playlist_id = ? AND t.art IS NOT NULL AND t.art != '' ORDER BY i.pos LIMIT 4)", {p["id"]});
        while (c.next())
            covers << c.value(0).toString();
        const QString image = m_listImages.value("playlist:" + p["id"].toString());
        p["covers"] = image.isEmpty() ? covers : QStringList{image};
        m_playlists << p;
    }
    emit playlistsChanged();
}

void Library::bumpPlaylist(int id)
{
    exec("UPDATE playlists SET updated_at = ? WHERE id = ?", {now(), id});
    loadPlaylists();
}

int Library::createPlaylist(const QString &name, const QVariantList &tracks)
{
    auto q = exec("INSERT INTO playlists(name, created_at, updated_at) VALUES(?, ?, ?)",
                  {name.trimmed().isEmpty() ? tr("New playlist") : name.trimmed(), now(), now()});
    const int id = q.lastInsertId().toInt();
    if (!tracks.isEmpty())
        addToPlaylist(id, tracks);
    else
        loadPlaylists();
    return id;
}

void Library::renamePlaylist(int id, const QString &name)
{
    if (name.trimmed().isEmpty())
        return;
    exec("UPDATE playlists SET name = ? WHERE id = ?", {name.trimmed(), id});
    bumpPlaylist(id);
}

void Library::deletePlaylist(int id)
{
    exec("DELETE FROM playlist_items WHERE playlist_id = ?", {id});
    exec("DELETE FROM playlists WHERE id = ?", {id});
    setListImage("playlist:" + QString::number(id), {});
}

void Library::setPinned(int id, bool pinned)
{
    exec("UPDATE playlists SET pinned = ? WHERE id = ?", {pinned, id});
    loadPlaylists();
}

QVariantMap Library::playlist(int id) const
{
    for (const auto &p : m_playlists)
        if (p.toMap().value("id").toInt() == id)
            return p.toMap();
    return {};
}

QVariantList Library::playlistTracks(int id) const
{
    return tracksFromQuery(R"(SELECT t.data, i.pos FROM playlist_items i JOIN tracks t ON t.key = i.track_key
        WHERE i.playlist_id = ? ORDER BY i.pos)", {id});
}

bool Library::setListImage(const QString &list, const QString &fileUrl)
{
    QString image;
    if (!fileUrl.isEmpty()) {
        QImage img(fileUrl.startsWith("file:") ? QUrl(fileUrl).toLocalFile() : fileUrl);
        if (img.isNull())
            return false;
        if (qMin(img.width(), img.height()) > 640)
            img = img.scaled(640, 640, Qt::KeepAspectRatioByExpanding, Qt::SmoothTransformation);
        // a new name each time, so the cached old picture never shows
        const QString path = dataDir() + "/covers/" + QString::number(QDateTime::currentMSecsSinceEpoch())
                             + (img.hasAlphaChannel() ? ".png" : ".jpg");
        QDir().mkpath(dataDir() + "/covers");
        if (!img.save(path, nullptr, 90))
            return false;
        image = QUrl::fromLocalFile(path).toString();
    }
    if (const QString old = m_listImages.take(list); !old.isEmpty())
        QFile::remove(QUrl(old).toLocalFile());
    if (!image.isEmpty())
        m_listImages[list] = image;
    exec("INSERT INTO lists(list, image) VALUES(?, ?) ON CONFLICT(list) DO UPDATE SET image = excluded.image", {list, image});
    ++m_listsRevision;
    emit listsChanged();
    if (list.startsWith("playlist:"))
        loadPlaylists();
    return true;
}

QVariantList Library::ordered(const QString &list, const QVariantList &tracks) const
{
    const QStringList keys = m_listOrders.value(list);
    if (keys.isEmpty())
        return tracks;
    QHash<QString, int> rank;
    for (int i = 0; i < keys.size(); ++i)
        rank.insert(keys[i], i);
    QVariantList out = tracks;
    std::stable_sort(out.begin(), out.end(), [&](const QVariant &a, const QVariant &b) {
        return rank.value(Tracks::key(a.toMap()), INT_MAX) < rank.value(Tracks::key(b.toMap()), INT_MAX);
    });
    return out;
}

void Library::setOrder(const QString &list, const QStringList &keys)
{
    if (keys.isEmpty())
        m_listOrders.remove(list);
    else
        m_listOrders[list] = keys;
    exec("INSERT INTO lists(list, track_order) VALUES(?, ?) ON CONFLICT(list) DO UPDATE SET track_order = excluded.track_order",
         {list, keys.join('\n')});
    ++m_listsRevision;
    emit listsChanged();
}

int Library::addToPlaylist(int id, const QVariantList &tracks)
{
    auto q = exec("SELECT COUNT(*) FROM playlist_items WHERE playlist_id = ?", {id});
    int pos = q.next() ? q.value(0).toInt() : 0;
    QSqlDatabase::database().transaction();
    int added = 0;
    for (const auto &v : tracks) {
        const QVariantMap t = v.toMap();
        if (t.isEmpty())
            continue;
        saveTrack(t);
        exec("INSERT INTO playlist_items(playlist_id, pos, track_key, added_at) VALUES(?, ?, ?, ?)", {id, pos++, Tracks::key(t), now()});
        ++added;
    }
    QSqlDatabase::database().commit();
    bumpPlaylist(id);
    return added;
}

void Library::removeFromPlaylist(int id, int position)
{
    exec("DELETE FROM playlist_items WHERE playlist_id = ? AND pos = ?", {id, position});
    exec("UPDATE playlist_items SET pos = pos - 1 WHERE playlist_id = ? AND pos > ?", {id, position});
    bumpPlaylist(id);
}

void Library::movePlaylistItem(int id, int from, int to)
{
    if (from == to)
        return;
    QSqlDatabase::database().transaction();
    exec("UPDATE playlist_items SET pos = -1 WHERE playlist_id = ? AND pos = ?", {id, from});
    if (from < to)
        exec("UPDATE playlist_items SET pos = pos - 1 WHERE playlist_id = ? AND pos > ? AND pos <= ?", {id, from, to});
    else
        exec("UPDATE playlist_items SET pos = pos + 1 WHERE playlist_id = ? AND pos >= ? AND pos < ?", {id, to, from});
    exec("UPDATE playlist_items SET pos = ? WHERE playlist_id = ? AND pos = -1", {to, id});
    QSqlDatabase::database().commit();
    bumpPlaylist(id);
}

QVariantList Library::duplicates(int id) const
{
    const QVariantList items = playlistTracks(id);
    QVariantList out;
    for (int i : Tracks::duplicates(items))
        out << items[i].toMap().value("position");
    return out;
}

bool Library::exportPlaylist(int id, const QString &fileUrl) const
{
    const QString path = fileUrl.startsWith("file:") ? QUrl(fileUrl).toLocalFile() : fileUrl;
    const QVariantList items = playlistTracks(id);
    QSaveFile out(path);
    if (!out.open(QIODevice::WriteOnly))
        return false;
    if (path.endsWith(".json", Qt::CaseInsensitive)) {
        QJsonArray arr;
        for (const auto &v : items) {
            QVariantMap t = v.toMap();
            t.remove("position");
            arr << QJsonObject::fromVariantMap(t);
        }
        out.write(QJsonDocument(QJsonObject{{"name", playlist(id).value("name").toString()}, {"tracks", arr}}).toJson());
    } else {
        QString text = "#EXTM3U\n";
        for (const auto &v : items) {
            const QVariantMap t = v.toMap();
            const QString src = t.value("source").toString();
            QString where = Tracks::playable(t);
            if (src == "spotify")
                where = "https://open.spotify.com/track/" + t.value("id").toString();
            const QString artist = t.value("artist").toString();
            text += QString("#EXTINF:%1,%2%3\n%4\n").arg(qRound(t.value("duration").toDouble()))
                        .arg(artist.isEmpty() ? QString() : artist + " - ", t.value("title").toString(), where);
        }
        out.write(text.toUtf8());
    }
    return out.commit();
}

int Library::importPlaylistFile(const QString &fileUrl)
{
    const QString path = fileUrl.startsWith("file:") ? QUrl(fileUrl).toLocalFile() : fileUrl;
    if (path.endsWith(".json", Qt::CaseInsensitive)) {
        QFile f(path);
        if (!f.open(QIODevice::ReadOnly))
            return -1;
        const QJsonObject o = QJsonDocument::fromJson(f.readAll()).object();
        return createPlaylist(o["name"].toString(QFileInfo(path).completeBaseName()), o["tracks"].toArray().toVariantList());
    }
    const QVariantList tracks = Tracks::open(path);
    return tracks.isEmpty() ? -1 : createPlaylist(QFileInfo(path).completeBaseName(), tracks);
}

void Library::setLiked(const QVariantMap &track, bool liked)
{
    const QString key = Tracks::key(track);
    if (liked == m_liked.contains(key))
        return;
    saveTrack(track);
    exec("UPDATE tracks SET liked_at = ? WHERE key = ?", {liked ? QVariant(now()) : QVariant(), key});
    if (liked)
        m_liked.insert(key);
    else
        m_liked.remove(key);
    ++m_likesRevision;
    emit likesChanged();
    emit likeToggled(track, liked);
}

void Library::mirrorLikes(const QString &source, const QVariantList &tracks)
{
    QSet<QString> keys;
    QSqlDatabase::database().transaction();
    const qint64 t0 = now();
    for (int i = 0; i < tracks.size(); ++i) {
        const QVariantMap t = tracks[i].toMap();
        const QString key = Tracks::key(t);
        keys.insert(key);
        saveTrack(t);
        if (!m_liked.contains(key)) {
            exec("UPDATE tracks SET liked_at = ? WHERE key = ?", {t0 - i, key});
            m_liked.insert(key);
        }
    }
    for (const QString &key : QSet<QString>(m_liked)) {
        if (key.startsWith(source + ':') && !keys.contains(key)) {
            exec("UPDATE tracks SET liked_at = NULL WHERE key = ?", {key});
            m_liked.remove(key);
        }
    }
    QSqlDatabase::database().commit();
    ++m_likesRevision;
    emit likesChanged();
}

QVariantList Library::likedTracks() const
{
    return tracksFromQuery("SELECT data FROM tracks WHERE liked_at IS NOT NULL ORDER BY liked_at DESC");
}

void Library::addHistory(const QVariantMap &track)
{
    saveTrack(track);
    exec("INSERT INTO history(track_key, played_at) VALUES(?, ?)", {Tracks::key(track), now()});
    ++m_historyRevision;
    emit historyChanged();
}

QVariantList Library::recentTracks(int limit) const
{
    return tracksFromQuery(R"(SELECT t.data FROM history h JOIN tracks t ON t.key = h.track_key
        GROUP BY h.track_key ORDER BY MAX(h.played_at) DESC LIMIT ?)", {limit});
}

QHash<QString, int> Library::playCounts() const
{
    QHash<QString, int> counts;
    for (auto q = exec("SELECT track_key, COUNT(*) FROM history GROUP BY track_key"); q.next();)
        counts[q.value(0).toString()] = q.value(1).toInt();
    return counts;
}

QVariantMap Library::cachedLyrics(const QString &key) const
{
    auto q = exec("SELECT body, synced, source FROM lyrics WHERE track_key = ?", {key});
    if (!q.next())
        return {};
    return {{"body", q.value(0)}, {"synced", q.value(1).toBool()}, {"source", q.value(2)}};
}

void Library::cacheLyrics(const QString &key, const QString &body, bool synced, const QString &source)
{
    exec("INSERT OR REPLACE INTO lyrics(track_key, body, synced, source, fetched_at) VALUES(?, ?, ?, ?, ?)",
         {key, body, synced, source, now()});
}
