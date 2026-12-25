#include "YouTube.h"
#include "Library.h"
#include "Player.h"
#include <QCoreApplication>
#include <QFile>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonObject>
#include <QProcess>
#include <QSaveFile>
#include <QSet>
#include <QStandardPaths>
#include <QTimer>

// no secrets here, the helper reads the browser login on every run
static QString stateFile()
{
    return QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/orangplayer/youtube.json";
}

static QString findHelper()
{
    if (const QString env = qEnvironmentVariable("ORANG_YTMUSIC"); !env.isEmpty())
        return env;
    const QString dir = QCoreApplication::applicationDirPath();
    for (const QString &p : {dir + "/orang-ytmusic", dir + "/../lib/orangplayer/orang-ytmusic", dir + "/../tools/orang-ytmusic"})
        if (QFileInfo(p).isExecutable())
            return QFileInfo(p).canonicalFilePath();
    return QStandardPaths::findExecutable("orang-ytmusic");
}

YouTube *YouTube::create(QQmlEngine *, QJSEngine *)
{
    static YouTube *s = new YouTube(nullptr);
    QJSEngine::setObjectOwnership(s, QJSEngine::CppOwnership);
    return s;
}

YouTube::YouTube(QObject *parent) : QObject(parent), m_helper(findHelper())
{
    QFile f(stateFile());
    if (available() && f.open(QIODevice::ReadOnly)) {
        const QJsonObject o = QJsonDocument::fromJson(f.readAll()).object();
        m_on = true;
        m_name = o["name"].toString();
        m_image = o["image"].toString();
        m_merged = o["merged"].toBool(true);
        QTimer::singleShot(0, this, &YouTube::refresh);
    }

    connect(Library::instance(), &Library::likeToggled, this, [this](const QVariantMap &t, bool liked) {
        // only yt music songs sync, plain youtube likes stay local
        if (!m_on || t.value("source").toString() != "ytmusic")
            return;
        run({"rate", t.value("id").toString(), liked ? "like" : "none"}, [](const QJsonDocument &, const QString &error) {
            if (!error.isEmpty())
                emit Player::instance()->error(tr("YouTube Music didn't save that like: %1").arg(error));
        });
    });
}

void YouTube::run(const QStringList &args, const Done &done)
{
    auto *p = new QProcess(this);
    connect(p, &QProcess::finished, this, [p, done](int code, QProcess::ExitStatus status) {
        p->deleteLater();
        if (status != QProcess::NormalExit || code != 0) {
            const QString err = QString::fromUtf8(p->readAllStandardError()).trimmed();
            return done({}, err.isEmpty() ? tr("the YouTube Music helper stopped") : err);
        }
        done(QJsonDocument::fromJson(p->readAllStandardOutput()), {});
    });
    // finished never comes for a helper that couldnt start
    connect(p, &QProcess::errorOccurred, this, [p, done](QProcess::ProcessError e) {
        if (e != QProcess::FailedToStart)
            return;
        p->deleteLater();
        done({}, p->errorString());
    });
    p->start(m_helper, args);
}

void YouTube::setBusy(bool b)
{
    if (m_busy != b) {
        m_busy = b;
        emit busyChanged();
    }
}

void YouTube::save()
{
    QSaveFile f(stateFile());
    if (!f.open(QIODevice::WriteOnly))
        return;
    f.write(QJsonDocument(QJsonObject{{"name", m_name}, {"image", m_image}, {"merged", m_merged}}).toJson(QJsonDocument::Compact));
    f.commit();
}

void YouTube::login()
{
    if (!available() || m_busy)
        return;
    setBusy(true);
    run({"account"}, [this](const QJsonDocument &d, const QString &error) {
        setBusy(false);
        if (!error.isEmpty())
            return emit Player::instance()->error(tr("Couldn't connect YouTube Music: %1").arg(error));
        m_on = true;
        m_name = d["name"].toString();
        m_image = d["image"].toString();
        m_merged = false;
        save();
        emit statusChanged();
        refresh();
    });
}

void YouTube::refresh()
{
    if (!m_on)
        return;
    run({"account"}, [this](const QJsonDocument &d, const QString &error) {
        if (!error.isEmpty())
            return emit Player::instance()->error(tr("Couldn't reach your YouTube Music account: %1").arg(error));
        m_name = d["name"].toString();
        m_image = d["image"].toString();
        save();
        emit statusChanged();
    });
    run({"playlists"}, [this](const QJsonDocument &d, const QString &error) {
        if (!error.isEmpty())
            return;
        m_playlists = d.array().toVariantList();
        emit playlistsChanged();
    });
    run({"albums"}, [this](const QJsonDocument &d, const QString &error) {
        if (!error.isEmpty())
            return;
        m_albums = d.array().toVariantList();
        emit playlistsChanged();
    });
    run({"home"}, [this](const QJsonDocument &d, const QString &error) {
        if (!error.isEmpty())
            return;
        m_home = d.array().toVariantList();
        emit homeChanged();
    });
    syncLikes();
}

void YouTube::syncLikes()
{
    const bool merge = !m_merged;
    run({"likes"}, [this, merge](const QJsonDocument &d, const QString &error) {
        if (!error.isEmpty())
            return emit Player::instance()->error(tr("Couldn't read your YouTube Music likes: %1").arg(error));
        QVariantList likes = d.array().toVariantList();
        if (merge) {
            QSet<QString> theirs;
            for (const auto &v : std::as_const(likes))
                theirs.insert(v.toMap().value("id").toString());
            for (const auto &v : Library::instance()->likedTracks()) {
                const QVariantMap t = v.toMap();
                if (t.value("source") != "ytmusic" || theirs.contains(t.value("id").toString()))
                    continue;
                likes << t;
                run({"rate", t.value("id").toString(), "like"}, [](const QJsonDocument &, const QString &) {});
            }
            m_merged = true;
            save();
        }
        Library::instance()->mirrorLikes("ytmusic", likes);
    });
}

void YouTube::loadPlaylist(const QString &id)
{
    run({"playlist", id}, [this, id](const QJsonDocument &d, const QString &error) {
        if (!error.isEmpty())
            return emit playlistFailed(id, error);
        emit playlistLoaded(id, d["name"].toString(), d["tracks"].toArray().toVariantList());
    });
}

void YouTube::logout()
{
    m_on = false;
    m_name.clear();
    m_image.clear();
    m_playlists.clear();
    m_albums.clear();
    m_home.clear();
    QFile::remove(stateFile());
    emit statusChanged();
    emit playlistsChanged();
    emit homeChanged();
}
