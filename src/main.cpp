#include "Discord.h"
#include "Downloads.h"
#include "Library.h"
#include "Lyrics.h"
#ifndef Q_OS_WIN
#include "Mpris.h"
#endif
#include "Player.h"
#include "Search.h"
#include "Skins.h"
#include "Spotify.h"
#include "Together.h"
#include "Visualizer.h"
#include <QDir>
#include <QFileInfo>
#include <QFontDatabase>
#include <QGuiApplication>
#include <QIcon>
#include <QLocalServer>
#include <QLocalSocket>
#include <QNetworkAccessManager>
#include <QNetworkDiskCache>
#include <QProcess>
#include <QPropertyAnimation>
#include <QQmlNetworkAccessManagerFactory>
#include <QQmlApplicationEngine>
#include <QQuickItem>
#include <QQuickStyle>
#include <QQuickWindow>
#include <QSettings>
#include <QStandardPaths>
#include <QTimer>
#include <QWheelEvent>
#include <deque>
#include <clocale>

static void migrateOldName()
{
    for (auto loc : {QStandardPaths::GenericConfigLocation, QStandardPaths::GenericDataLocation, QStandardPaths::GenericCacheLocation}) {
        const QString base = QStandardPaths::writableLocation(loc);
        if (QFileInfo::exists(base + "/orang-player") && !QFileInfo::exists(base + "/orangplayer"))
            QDir(base).rename("orang-player", "orangplayer");
    }
    const QString cfg = QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation) + "/orangplayer/";
    if (QFileInfo::exists(cfg + "orang-player.conf") && !QFileInfo::exists(cfg + "orangplayer.conf"))
        QDir(cfg).rename("orang-player.conf", "orangplayer.conf");
    QDir(QStandardPaths::writableLocation(QStandardPaths::GenericCacheLocation) + "/orangplayer/orang-player").removeRecursively();
    const QString music = QStandardPaths::writableLocation(QStandardPaths::MusicLocation);
    const QString oldDownloads = (music.isEmpty() ? QDir::homePath() + "/Music" : music) + "/Orang Player";
    QSettings settings;
    if (!settings.contains("downloads/folder") && QFileInfo::exists(oldDownloads))
        settings.setValue("downloads/folder", oldDownloads);
}

class CoverNam : public QNetworkAccessManager
{
protected:
    QNetworkReply *createRequest(Operation op, const QNetworkRequest &request, QIODevice *data) override
    {
        QNetworkRequest r(request);
        r.setAttribute(QNetworkRequest::CacheLoadControlAttribute, QNetworkRequest::PreferCache);
        return QNetworkAccessManager::createRequest(op, r, data);
    }
};
class CoverNamFactory : public QQmlNetworkAccessManagerFactory
{
public:
    QNetworkAccessManager *create(QObject *parent) override
    {
        auto *nam = new CoverNam;
        nam->setParent(parent);
        auto *cache = new QNetworkDiskCache(nam);
        cache->setCacheDirectory(QStandardPaths::writableLocation(QStandardPaths::GenericCacheLocation) + "/orangplayer/covers");
        cache->setMaximumCacheSize(200 << 20);
        nam->setCache(cache);
        return nam;
    }
};

// qt stops a trackpad scroll dead on lift, this keeps the flick going
class TrackpadFling : public QObject
{
    std::deque<std::pair<qint64, QPointF>> m_recent;
    QElapsedTimer m_clock;

public:
    TrackpadFling() { m_clock.start(); }
    bool eventFilter(QObject *obj, QEvent *e) override
    {
        if (e->type() != QEvent::Wheel)
            return false;
        auto *w = static_cast<QWheelEvent *>(e);
        // mouse wheels have no scroll phases, this is a second guard
        if (w->phase() == Qt::NoScrollPhase || (w->pointingDevice() && w->pointingDevice()->type() == QInputDevice::DeviceType::Mouse))
            return obj->inherits("QQuickFlickable") && wheel(static_cast<QQuickItem *>(obj), w);
        auto *win = qobject_cast<QQuickWindow *>(obj);
        if (!win)
            return false;
        const qint64 now = m_clock.elapsed();
        if (w->phase() == Qt::ScrollBegin)
            m_recent.clear();
        else if (w->phase() == Qt::ScrollUpdate && !w->pixelDelta().isNull())
            m_recent.emplace_back(now, QPointF(w->pixelDelta()));
        else if (w->phase() == Qt::ScrollEnd)
            fling(win, w->position(), now);
        while (!m_recent.empty() && now - m_recent.front().first > 100)
            m_recent.pop_front();
        return false;
    }
    void fling(QQuickWindow *win, QPointF pos, qint64 now)
    {
        if (m_recent.empty() || now - m_recent.back().first > 50)
            return m_recent.clear();
        QPointF sum;
        for (const auto &r : m_recent)
            sum += r.second;
        const qreal secs = std::max<qint64>(16, now - m_recent.front().first) / 1000.0;
        QPointF v = sum / secs;
        m_recent.clear();
        const bool vertical = std::abs(v.y()) >= std::abs(v.x());
        v = vertical ? QPointF(0, std::clamp(v.y(), -5000.0, 5000.0)) : QPointF(std::clamp(v.x(), -5000.0, 5000.0), 0);
        if (std::abs(v.x() + v.y()) < 300)
            return;
        QQuickItem *it = win->contentItem();
        while (QQuickItem *c = it->childAt(it->mapFromScene(pos).x(), it->mapFromScene(pos).y()))
            it = c;
        for (; it; it = it->parentItem()) {
            if (!it->inherits("QQuickFlickable"))
                continue;
            const bool scrolls = vertical ? it->property("contentHeight").toReal() > it->height() + 1
                                          : it->property("contentWidth").toReal() > it->width() + 1;
            if (scrolls) {
                QPointer<QQuickItem> f = it;
                // after the flickable has handled the end of the scroll itself
                QTimer::singleShot(0, f, [f, v] { QMetaObject::invokeMethod(f, "flick", Q_ARG(qreal, v.x()), Q_ARG(qreal, v.y())); });
                return;
            }
        }
    }
    // qt wheel flicks cap fast spins and jump on one notch, so scroll ourselves
    bool wheel(QQuickItem *f, QWheelEvent *w)
    {
        if (!f->property("interactive").toBool())
            return false;
        const QPoint d = w->angleDelta();
        const bool sideways = std::abs(d.x()) > std::abs(d.y());
        const qreal step = -(sideways ? d.x() : d.y());
        const bool canY = f->property("contentHeight").toReal() > f->height() + 1;
        const bool canX = f->property("contentWidth").toReal() > f->width() + 1;
        const bool y = !sideways && canY;
        if (step == 0 || (!y && !canX))
            return false;
        const char *prop = y ? "contentY" : "contentX";
        const qreal lo = y ? f->property("originY").toReal() - f->property("topMargin").toReal()
                           : f->property("originX").toReal() - f->property("leftMargin").toReal();
        const qreal hi = y ? f->property("originY").toReal() + f->property("contentHeight").toReal() + f->property("bottomMargin").toReal() - f->height()
                           : f->property("originX").toReal() + f->property("contentWidth").toReal() + f->property("rightMargin").toReal() - f->width();
        auto *anim = f->findChild<QPropertyAnimation *>("wheel", Qt::FindDirectChildrenOnly);
        const bool going = anim && anim->state() == QAbstractAnimation::Running && anim->propertyName() == prop;
        const qreal now = f->property(prop).toReal();
        const qreal target = std::clamp((going ? anim->endValue().toReal() : now) + step, lo, std::max(lo, hi));
        if (!going && std::abs(target - now) < 0.5)
            return false;
        if (!anim) {
            anim = new QPropertyAnimation(f);
            anim->setObjectName("wheel");
            anim->setTargetObject(f);
            anim->setDuration(160);
            anim->setEasingCurve(QEasingCurve::OutCubic);
        }
        anim->stop();
        anim->setPropertyName(prop);
        anim->setStartValue(now);
        anim->setEndValue(target);
        anim->start();
        return true;
    }
};

#ifdef Q_OS_WIN
static void registerLinks()
{
    QSettings s("HKEY_CURRENT_USER\\Software\\Classes\\orangplayer", QSettings::NativeFormat);
    const QString exe = QDir::toNativeSeparators(QCoreApplication::applicationFilePath());
    s.setValue("Default", "URL:OrangPlayer");
    s.setValue("URL Protocol", "");
    s.setValue("DefaultIcon/Default", exe + ",0");
    s.setValue("shell/open/command/Default", '"' + exe + "\" \"%1\"");
}
#endif

int main(int argc, char *argv[])
{
#ifdef Q_OS_WIN
    // or yt-dlp prints titles as question marks on windows
    qputenv("PYTHONUTF8", "1");
    qputenv("PYTHONIOENCODING", "utf-8");
#else
    // kde gives its file picker only to widget apps, the portal works for all
    if (qEnvironmentVariableIsEmpty("QT_QPA_PLATFORMTHEME"))
        qputenv("QT_QPA_PLATFORMTHEME", "xdgdesktopportal");
#endif
    QQuickWindow::setGraphicsApi(QSGRendererInterface::OpenGL);
    // a window only gets alpha at creation, see through skins load later
    QQuickWindow::setDefaultAlphaBuffer(true);
    QGuiApplication app(argc, argv);
    app.setOrganizationName("orangplayer");
    app.setApplicationName("orangplayer");
    app.setApplicationVersion(QStringLiteral(ORANGPLAYER_VERSION));
    app.setApplicationDisplayName("OrangPlayer");
    app.setDesktopFileName("orangplayer");
    migrateOldName();
#ifdef Q_OS_WIN
    // youtube changes often, an old yt-dlp stops playing it
    if (QSettings s; s.value("ytdlp/updated").toDate() != QDate::currentDate()) {
        s.setValue("ytdlp/updated", QDate::currentDate());
        auto *update = new QProcess(&app);
        QObject::connect(update, &QProcess::finished, update, &QObject::deleteLater);
        update->start(Tracks::ytdlp(), {"-U"});
    }
#endif
    app.setWindowIcon(QIcon(":/qt/qml/Orang/assets/logo.svg"));
#ifdef Q_OS_WIN
    const QString socketName = "orangplayer-" + qEnvironmentVariable("USERNAME");
    registerLinks();
#else
    const QString socketName = QStandardPaths::writableLocation(QStandardPaths::RuntimeLocation) + "/orangplayer.sock";
#endif
    if (!app.arguments().join(' ').contains("--quit-after=")) {
        QLocalSocket running;
        running.connectToServer(socketName);
        if (running.waitForConnected(500)) {
            QStringList args;
            for (const QString &arg : app.arguments().mid(1))
                args << (QFileInfo::exists(arg) ? QFileInfo(arg).absoluteFilePath() : arg);
            running.write(args.join('\n').toUtf8());
            running.waitForBytesWritten(1000);
            return 0;
        }
    }

    // mpv wont start with any other number locale
    std::setlocale(LC_NUMERIC, "C");

    QFontDatabase::addApplicationFont(":/qt/qml/Orang/assets/fonts/Inter.ttf");
    QFont font("Inter");
    font.setPixelSize(13);
    app.setFont(font);
    QQuickStyle::setStyle("Basic");

    Player player(nullptr);
    Library library(nullptr);
    Lyrics lyrics(nullptr);
    Search search(nullptr);
    Spotify spotify(nullptr);
    Downloads downloads(nullptr);
    Skins skins(nullptr);
    Discord discord(nullptr);
    Visualizer visualizer(nullptr);
    Together together(nullptr);
#ifndef Q_OS_WIN
    MprisRoot *mpris = startMpris(&app);
#endif

    TrackpadFling fling;
    app.installEventFilter(&fling);

    QQmlApplicationEngine engine;
    CoverNamFactory namFactory;
    engine.setNetworkAccessManagerFactory(&namFactory);
    QObject::connect(&engine, &QQmlApplicationEngine::objectCreationFailed, &app, [] { QCoreApplication::exit(1); }, Qt::QueuedConnection);
    engine.addImageProvider("wmp", new WmpImages);
    engine.loadFromModule("Orang", "Main");

    int quitAfter = 0;
    QVariantList tracks;
    for (const QString &arg : app.arguments().mid(1)) {
        if (arg.startsWith("--quit-after="))
            quitAfter = arg.mid(13).toInt();
        else if (arg == "--audio")
            player.setAudioOnly(true);
        else if (arg.startsWith("--join="))
            together.join(arg.mid(7));
        else if (arg.startsWith("orangplayer:") || arg.startsWith("https://player.oranges.lt/join/"))
            together.join(arg);
        else
            tracks += Tracks::open(arg);
    }
    QLocalServer instance;
    if (auto *window = engine.rootObjects().isEmpty() ? nullptr : qobject_cast<QQuickWindow *>(engine.rootObjects().first())) {
        auto raise = [window] {
            window->show();
            window->raise();
            window->requestActivate();
        };
#ifndef Q_OS_WIN
        QObject::connect(mpris, &MprisRoot::raiseRequested, window, raise);
#endif
        // nobody answered above, so a leftover socket is from a crash
        QLocalServer::removeServer(socketName);
        instance.listen(socketName);
        QObject::connect(&instance, &QLocalServer::newConnection, window, [&instance, &player, raise] {
            QLocalSocket *s = instance.nextPendingConnection();
            QObject::connect(s, &QLocalSocket::disconnected, s, [s, &player, raise] {
                QVariantList opened;
                for (const QString &arg : QString::fromUtf8(s->readAll()).split('\n', Qt::SkipEmptyParts))
                    if (arg.startsWith("--join="))
                        Together::create(nullptr, nullptr)->join(arg.mid(7));
                    else if (arg.startsWith("orangplayer:") || arg.startsWith("https://player.oranges.lt/join/"))
                        Together::create(nullptr, nullptr)->join(arg);
                    else if (!arg.startsWith("--"))
                        opened += Tracks::open(arg);
                if (!opened.isEmpty())
                    player.playTracks(opened);
                raise();
                s->deleteLater();
            });
        });
    }

    if (auto *window = engine.rootObjects().isEmpty() ? nullptr : qobject_cast<QQuickWindow *>(engine.rootObjects().first()))
        QObject::connect(window, &QQuickWindow::frameSwapped, &player, [&player, tracks] { player.playTracks(tracks); }, Qt::SingleShotConnection);

    if (quitAfter > 0) {
        QTimer::singleShot(quitAfter * 1000, &app, [&player, &engine] {
            auto *window = engine.rootObjects().isEmpty() ? nullptr : qobject_cast<QQuickWindow *>(engine.rootObjects().first());
            if (const QString shot = qEnvironmentVariable("ORANG_SCREENSHOT"); window && !shot.isEmpty())
                window->grabWindow().save(shot);
            const auto t = player.track();
            printf("title=%s artist=%s source=%s position=%.1f duration=%.1f paused=%d idle=%d video=%d canVideo=%d volume=%.0f\n",
                   qPrintable(t.value("title").toString()), qPrintable(t.value("artist").toString()),
                   qPrintable(t.value("source").toString()), player.position(), player.duration(), player.paused(),
                   player.idle(), player.hasVideo(), player.canVideo(), player.volume());
            fflush(stdout);
            QCoreApplication::quit();
        });
    }
    return app.exec();
}
