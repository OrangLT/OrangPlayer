#include "Spotify.h"
#include "Library.h"
#include "Lyrics.h"
#include "Player.h"
#include "Search.h"
#include <QCoreApplication>
#include <QFile>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <cmath>
#include <QJsonObject>
#include <QStandardPaths>
#include <QTimer>
#include <algorithm>
#include <cmath>
#include <random>

Spotify *Spotify::s_instance = nullptr;

Spotify *Spotify::create(QQmlEngine *, QJSEngine *)
{
    QJSEngine::setObjectOwnership(s_instance, QJSEngine::CppOwnership);
    return s_instance;
}

static QString listsFile()
{
    return QStandardPaths::writableLocation(QStandardPaths::GenericCacheLocation) + "/orangplayer/spotify-lists.json";
}

#ifdef Q_OS_WIN
#define EXE ".exe"
#else
#define EXE ""
#endif

static QString findSidecar()
{
    if (const QString env = qEnvironmentVariable("ORANG_SPOTIFY"); !env.isEmpty())
        return env;
    const QString dir = QCoreApplication::applicationDirPath();
    for (const QString &p : {dir + "/orang-spotify" EXE, dir + "/../lib/orangplayer/orang-spotify"})
        if (QFileInfo(p).isExecutable())
            return QFileInfo(p).canonicalFilePath();
    QFileInfo best;
    for (const QString &p : {dir + "/../spotify/target/release/orang-spotify", dir + "/../spotify/target/debug/orang-spotify"})
        if (const QFileInfo fi(p); fi.isExecutable() && (!best.exists() || fi.lastModified() > best.lastModified()))
            best = fi;
    return best.exists() ? best.canonicalFilePath() : QStandardPaths::findExecutable("orang-spotify");
}

Spotify::Spotify(QObject *parent) : QObject(parent), m_program(findSidecar())
{
    s_instance = this;

    QFile f(listsFile());
    if (f.open(QIODevice::ReadOnly)) {
        const QVariantMap saved = QJsonDocument::fromJson(f.readAll()).toVariant().toMap();
        m_playlists = saved["playlists"].toList();
        const QVariantMap lists = saved["lists"].toMap();
        for (auto it = lists.begin(); it != lists.end(); ++it)
            m_playlistCache[it.key()] = it.value().toMap();
    }
    m_saveLists.setSingleShot(true);
    m_saveLists.setInterval(2000);
    connect(&m_saveLists, &QTimer::timeout, this, &Spotify::saveLists);

    connect(Lyrics::instance(), &Lyrics::wanted, this, [this](const QVariantMap &t) {
        if (!m_loggedIn || t.value("source") != "spotify")
            return;
        const QString key = Tracks::key(t);
        send({{"cmd", "lyrics"}, {"track", t.value("id")}}, [key](const QJsonValue &r, const QString &) {
            const QJsonObject o = r.toObject();
            if (!o.isEmpty())
                Lyrics::instance()->provide(key, o["body"].toString(), o["synced"].toBool(), "spotify");
        });
    });

    connect(Library::instance(), &Library::likeToggled, this, [this](const QVariantMap &t, bool liked) {
        if (!m_loggedIn || t.value("source") != "spotify")
            return;
        send({{"cmd", "like"}, {"uri", "spotify:track:" + t.value("id").toString()}, {"on", liked}},
             [](const QJsonValue &, const QString &error) {
                 if (!error.isEmpty())
                     emit Player::instance()->error(tr("Spotify didn't save that like: %1").arg(error));
             });
    });

    start();
}

Spotify::~Spotify()
{
    if (m_proc) {
        m_proc->disconnect(this);
        m_proc->write("{\"cmd\":\"quit\"}\n");
        m_proc->closeWriteChannel();
        if (!m_proc->waitForFinished(1500))
            m_proc->kill();
    }
}

void Spotify::start()
{
    if (m_program.isEmpty())
        return;
    m_proc = new QProcess(this);
    m_proc->setProcessChannelMode(QProcess::ForwardedErrorChannel);
    // same name as mpv audio-client-name, so pipewire keeps one shared volume
    auto env = QProcessEnvironment::systemEnvironment();
    env.insert("PULSE_PROP_application.name", "orangplayer");
    m_proc->setProcessEnvironment(env);
    connect(m_proc, &QProcess::readyReadStandardOutput, this, &Spotify::read);
    connect(m_proc, &QProcess::finished, this, [this] {
        m_proc->deleteLater();
        m_proc = nullptr;
        for (const Reply &r : std::as_const(m_replies))
            if (r)
                r({}, tr("Spotify stopped"));
        m_replies.clear();
        m_loggedIn = false;
        emit statusChanged();
        setBusy(false);
        if (m_restarts++ < 3)
            QTimer::singleShot(2000, this, &Spotify::start);
    });
    const QString data = QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/orangplayer";
    m_proc->start(m_program, {data});
}

void Spotify::send(const QVariantMap &msg, Reply reply)
{
    if (!m_proc) {
        if (reply)
            reply({}, tr("Spotify isn't running"));
        return;
    }
    QJsonObject o = QJsonObject::fromVariantMap(msg);
    const int id = m_nextId++;
    o["id"] = id;
    if (reply)
        m_replies.insert(id, reply);
    m_proc->write(QJsonDocument(o).toJson(QJsonDocument::Compact) + '\n');
}

void Spotify::read()
{
    m_buffer += m_proc->readAllStandardOutput();
    int nl;
    while ((nl = m_buffer.indexOf('\n')) >= 0) {
        const QByteArray line = m_buffer.left(nl);
        m_buffer.remove(0, nl + 1);
        const QJsonObject o = QJsonDocument::fromJson(line).object();
        if (!o.isEmpty())
            handle(o);
    }
}

void Spotify::handle(const QJsonObject &o)
{
    if (o.contains("id")) {
        if (const Reply r = m_replies.take(o["id"].toInt()))
            r(o["result"], o["error"].toString());
        return;
    }
    const QString ev = o["event"].toString();
    if (ev == "status") {
        const bool was = m_loggedIn;
        m_loggedIn = o["loggedIn"].toBool();
        m_premium = o["premium"].toBool();
        m_search = o["search"].toBool();
        m_name = o["name"].toString();
        m_user = o["user"].toString();
        m_image = o["image"].toString();
        emit statusChanged();
        if (m_loggedIn && !m_searchHook) {
            m_searchHook = connect(Search::instance(), &Search::spotifyWanted, this, [this](const QString &query) {
                if (m_search) {
                    send({{"cmd", "search"}, {"query", query}}, [query](const QJsonValue &r, const QString &error) {
                        Search::instance()->provide(query, "spotify", r.toArray().toVariantList(), error);
                    });
                    return;
                }
                QVariantList hits;
                QSet<QString> seen;
                const QStringList words = query.toLower().split(' ', Qt::SkipEmptyParts);
                auto scan = [&](const QVariantList &list) {
                    for (const auto &v : list) {
                        const QVariantMap t = v.toMap();
                        const QString hay = (t["title"].toString() + ' ' + t["artist"].toString() + ' ' + t["album"].toString()).toLower();
                        if (std::all_of(words.begin(), words.end(), [&](const QString &w) { return hay.contains(w); })
                            && !seen.contains(t["id"].toString())) {
                            seen.insert(t["id"].toString());
                            hits << t;
                        }
                    }
                };
                scan(m_liked);
                for (const auto &p : std::as_const(m_playlistCache))
                    scan(p["tracks"].toList());
                Search::instance()->provide(query, "spotify", hits.mid(0, 50));
            });
        } else if (!m_loggedIn && m_searchHook) {
            disconnect(m_searchHook);
            m_searchHook = {};
        }
        if (m_loggedIn && !was) {
            m_restarts = 0;
            syncLibrary();
        }
    } else if (ev == "error") {
        emit Player::instance()->error(o["message"].toString());
    } else if (!ev.isEmpty()) {
        Player::instance()->remoteEvent(ev, o["uri"].toString(), o["position"].toDouble());
    }
}

void Spotify::setBusy(bool b)
{
    if (b != m_busy) {
        m_busy = b;
        emit busyChanged();
    }
}

void Spotify::login()
{
    setBusy(true);
    send({{"cmd", "login"}}, [this](const QJsonValue &, const QString &error) {
        setBusy(false);
        if (!error.isEmpty())
            emit Player::instance()->error(tr("Spotify login failed: %1").arg(error));
    });
}

void Spotify::logout()
{
    send({{"cmd", "logout"}});
    m_playlists.clear();
    m_liked.clear();
    m_playlistCache.clear();
    QFile::remove(listsFile());
    emit playlistsChanged();
}

void Spotify::saveLists()
{
    QVariantMap lists;
    for (auto it = m_playlistCache.begin(); it != m_playlistCache.end(); ++it)
        lists[it.key()] = it.value();
    QFile f(listsFile());
    if (f.open(QIODevice::WriteOnly))
        f.write(QJsonDocument::fromVariant(QVariantMap{{"playlists", m_playlists}, {"lists", lists}}).toJson(QJsonDocument::Compact));
}

void Spotify::searchLogin()
{
    setBusy(true);
    send({{"cmd", "search_login"}}, [this](const QJsonValue &, const QString &error) {
        setBusy(false);
        if (!error.isEmpty())
            emit Player::instance()->error(tr("Spotify search login failed: %1").arg(error));
    });
}

void Spotify::refresh()
{
    if (m_loggedIn)
        syncLibrary();
}

void Spotify::syncLibrary()
{
    send({{"cmd", "playlists"}}, [this](const QJsonValue &r, const QString &error) {
        if (!error.isEmpty())
            return;
        m_playlists = r.toArray().toVariantList();
        emit playlistsChanged();
        m_saveLists.start();
        for (const auto &p : m_playlists.mid(0, 50))
            loadPlaylist(p.toMap().value("uri").toString(), true);
    });
    send({{"cmd", "liked"}}, [this](const QJsonValue &r, const QString &error) {
        if (!error.isEmpty()) {
            emit Player::instance()->error(tr("Couldn't read your Spotify likes: %1").arg(error));
            return;
        }
        m_liked = r.toArray().toVariantList();
        Library::instance()->mirrorLikes("spotify", m_liked);
    });
}

void Spotify::loadPlaylist(const QString &uri, bool fresh)
{
    if (!fresh && m_playlistCache.contains(uri)) {
        const QVariantMap p = m_playlistCache[uri];
        emit playlistLoaded(uri, p["name"].toString(), p["tracks"].toList());
        return;
    }
    send({{"cmd", "playlist"}, {"uri", uri}}, [this, uri](const QJsonValue &r, const QString &error) {
        if (!error.isEmpty()) {
            emit playlistFailed(uri, error);
            return;
        }
        const QVariantMap p = r.toObject().toVariantMap();
        m_playlistCache[uri] = p;
        m_saveLists.start();
        emit playlistLoaded(uri, p["name"].toString(), p["tracks"].toList());
    });
}

void Spotify::removePlaylist(const QString &uri)
{
    send({{"cmd", "follow"}, {"uri", uri}, {"on", false}}, [this, uri](const QJsonValue &, const QString &error) {
        if (!error.isEmpty()) {
            emit Player::instance()->error(tr("Spotify didn't remove that playlist: %1").arg(error));
            return;
        }
        m_playlists.removeIf([&](const QVariant &p) { return p.toMap().value("uri") == uri; });
        m_playlistCache.remove(uri);
        m_saveLists.start();
        emit playlistsChanged();
    });
}

void Spotify::play(const QVariantMap &track, double start, bool paused)
{
    send({{"cmd", "play"}, {"uri", "spotify:track:" + track.value("id").toString()}, {"position", start}, {"paused", paused}});
}

void Spotify::setPaused(bool paused)
{
    send({{"cmd", paused ? "pause" : "resume"}});
}

void Spotify::seek(double seconds)
{
    send({{"cmd", "seek"}, {"position", seconds}});
}

void Spotify::stop()
{
    send({{"cmd", "stop"}});
}

void Spotify::setEffects(const QVariantList &eq, double balance, double width)
{
    send({{"cmd", "effects"}, {"eq", eq}, {"balance", balance}, {"width", width}});
}

void Spotify::setVolume(double volume)
{
    // same cubic curve as the mpv volume, the helper mixer is linear
    send({{"cmd", "volume"}, {"value", std::pow(volume / 100, 3) * 100}});
}

void Spotify::suggest(const QVariantList &seeds, const QVariantList &exclude, const QString &tag)
{
    suggest(seeds, exclude, [this, tag](const QVariantList &tracks) { emit suggested(tag, tracks); });
}

void Spotify::suggest(const QVariantList &seeds, const QVariantList &exclude, std::function<void(const QVariantList &)> done)
{
    const QHash<QString, int> plays = Library::instance()->playCounts();
    QList<QPair<double, QString>> picked;
    for (const auto &v : seeds)
        if (const QVariantMap t = v.toMap(); t.value("source") == "spotify")
            picked.append({1 + std::log1p(plays.value(Tracks::key(t))), t.value("id").toString()});
    std::shuffle(picked.begin(), picked.end(), std::mt19937(std::random_device()()));
    std::stable_sort(picked.begin(), picked.end(), [](const auto &a, const auto &b) { return a.first > b.first; });
    picked = picked.mid(0, 5);
    if (picked.isEmpty() || !m_loggedIn) {
        done({});
        return;
    }

    struct Pool {
        QSet<QString> skip;
        QHash<QString, double> score;
        QHash<QString, QVariantMap> tracks;
        int waiting;
    };
    auto pool = std::make_shared<Pool>();
    pool->waiting = picked.size();
    for (const auto &v : seeds + exclude)
        pool->skip.insert(Tracks::key(v.toMap()));

    for (const auto &[weight, id] : picked) {
        send({{"cmd", "radio"}, {"uri", "spotify:track:" + id}, {"count", 50}}, [pool, weight, done](const QJsonValue &r, const QString &) {
            const QJsonArray list = r.toArray();
            for (int rank = 0; rank < list.size(); ++rank) {
                const QVariantMap t = list[rank].toObject().toVariantMap();
                const QString key = Tracks::key(t);
                if (pool->skip.contains(key))
                    continue;
                pool->score[key] += weight / (1 + rank / 10.0);
                pool->tracks[key] = t;
            }
            if (--pool->waiting > 0)
                return;
            QStringList keys = pool->score.keys();
            std::sort(keys.begin(), keys.end(), [&](const QString &a, const QString &b) { return pool->score[a] > pool->score[b]; });
            QHash<QString, int> perArtist;
            QVariantList out;
            for (const QString &k : keys) {
                const QString artist = pool->tracks[k].value("artist").toString().section(',', 0, 0);
                if (perArtist[artist]++ < 2)
                    out << pool->tracks[k];
                if (out.size() == 20)
                    break;
            }
            done(out);
        });
    }
}
