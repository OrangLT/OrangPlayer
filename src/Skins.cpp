#include "Skins.h"
#include <QCoreApplication>
#include <QCryptographicHash>
#include <QDateTime>
#include <QDir>
#include <QDirIterator>
#include <QFileSystemWatcher>
#include <QImageReader>
#include <QJsonDocument>
#include <QJsonObject>
#include <QProcess>
#include <QRegularExpression>
#include <QSettings>
#include <QStandardPaths>
#include <QStringDecoder>
#include <QTimer>
#include <QUrl>
#include <QUrlQuery>
#include <QWindow>

static Skins *s_instance = nullptr;

Skins *Skins::create(QQmlEngine *, QJSEngine *)
{
    QJSEngine::setObjectOwnership(s_instance, QJSEngine::CppOwnership);
    return s_instance;
}

Skins::Skins(QObject *parent) : QObject(parent), m_watcher(new QFileSystemWatcher(this))
{
    s_instance = this;
    QDir().mkpath(userDir());
    auto *debounce = new QTimer(this);
    debounce->setSingleShot(true);
    debounce->setInterval(500);
    connect(debounce, &QTimer::timeout, this, &Skins::rescan);
    connect(m_watcher, &QFileSystemWatcher::directoryChanged, debounce, qOverload<>(&QTimer::start));
    connect(m_watcher, &QFileSystemWatcher::fileChanged, debounce, qOverload<>(&QTimer::start));
    rescan();
}

QString Skins::userDir() const
{
    return QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation) + "/orangplayer/skins";
}

void Skins::rescan()
{
    const QString app = QCoreApplication::applicationDirPath();
    const QStringList shipped{app + "/../share/orangplayer/skins", app + "/../skins"};

    QVariantList found;
    QStringList seen;
    auto scan = [&](const QString &base, bool builtin) {
        for (const QFileInfo &dir : QDir(base).entryInfoList(QDir::Dirs | QDir::NoDotAndDotDot, QDir::Name)) {
            QFile json(dir.filePath() + "/skin.json");
            const QString qml = dir.filePath() + "/Skin.qml";
            if (!json.open(QIODevice::ReadOnly) || !QFileInfo::exists(qml))
                continue;
            QVariantMap s = QJsonDocument::fromJson(json.readAll()).object().toVariantMap();
            const QString id = (builtin ? "" : "user:") + dir.fileName();
            if (seen.contains(id))
                continue;
            seen << id;
            s["id"] = id;
            s["builtin"] = builtin;
            s["dir"] = dir.canonicalFilePath();
            s["source"] = QUrl::fromLocalFile(QFileInfo(qml).canonicalFilePath()).toString();
            if (!s.contains("name"))
                s["name"] = dir.fileName();
            if (const QString preview = dir.filePath() + "/preview.png"; QFileInfo::exists(preview))
                s["preview"] = QUrl::fromLocalFile(preview).toString();
            found << s;
        }
    };
    for (const QString &dir : shipped)
        scan(dir, true);
    scan(userDir(), false);
    for (const QFileInfo &f : QDir(userDir()).entryInfoList({"*.wmz", "*.zip"}, QDir::Files, QDir::Name)) {
        for (const QVariant &v : importWmp(f.filePath())) {
            if (!seen.contains(v.toMap()["id"].toString())) {
                seen << v.toMap()["id"].toString();
                found << v;
            }
        }
    }


    found.prepend(QVariantMap{{"id", "mini"}, {"name", "Mini"}, {"author", "OrangPlayer"}, {"builtin", true},
                              {"description", "A small bar that stays on top"}, {"source", "qrc:/qt/qml/Orang/MiniPlayer.qml"},
                              {"frameless", true}, {"onTop", true}, {"width", 380}, {"height", 96}});
    found.prepend(QVariantMap{{"id", "default"}, {"name", "Orang"}, {"author", "OrangPlayer"}, {"builtin", true},
                              {"description", "The full player"}});
    m_skins = found;

    if (!m_watcher->directories().isEmpty())
        m_watcher->removePaths(m_watcher->directories());
    if (!m_watcher->files().isEmpty())
        m_watcher->removePaths(m_watcher->files());
    m_watcher->addPath(userDir());
    for (const auto &v : std::as_const(m_skins)) {
        const QVariantMap s = v.toMap();
        if (!s["builtin"].toBool())
            m_watcher->addPath(s["dir"].toString());
    }
    emit skinsChanged();
}

QVariantMap Skins::skin(const QString &id) const
{
    for (const auto &v : m_skins)
        if (v.toMap().value("id") == id)
            return v.toMap();
    return m_skins.value(0).toMap();
}

void Skins::remakeWindow(QWindow *window)
{
    window->destroy();
    window->show();
}

// trust is tied to the files, editing a skin asks again
QString Skins::fingerprint(const QString &dir)
{
    QCryptographicHash hash(QCryptographicHash::Sha1);
    QDirIterator it(dir, QDir::Files, QDirIterator::Subdirectories);
    QStringList files;
    while (it.hasNext())
        files << it.next();
    files.sort();
    for (const QString &f : files) {
        QFile file(f);
        if (file.open(QIODevice::ReadOnly)) {
            hash.addData(f.toUtf8());
            hash.addData(file.readAll());
        }
    }
    return hash.result().toHex();
}

bool Skins::trusted(const QString &id) const
{
    const QVariantMap s = skin(id);
    if (s.value("builtin").toBool())
        return true;
    return QSettings().value("skins/trusted/" + id).toString() == fingerprint(s.value("dir").toString());
}

void Skins::trust(const QString &id)
{
    const QVariantMap s = skin(id);
    QSettings().setValue("skins/trusted/" + id, fingerprint(s.value("dir").toString()));
}

QString Skins::readText(const QString &path)
{
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly))
        return {};
    const QByteArray data = f.readAll();
    // utf-16 with or without bom, else the old windows codepage
    if (data.startsWith("\xff\xfe") || data.startsWith("\xfe\xff") || (data.size() > 1 && data[1] == 0)) {
        QStringDecoder utf16(data.startsWith("\xfe\xff") ? QStringDecoder::Utf16BE : QStringDecoder::Utf16LE);
        return QString(utf16(data)).remove(QChar(0xfeff));
    }
    if (data.startsWith("\xef\xbb\xbf"))
        return QString::fromUtf8(data.mid(3));
    return QString::fromLatin1(data);
}

static QString unescape(QString v)
{
    static const QRegularExpression num("&#(x?)([0-9a-fA-F]+);");
    for (auto m = num.match(v); m.hasMatch(); m = num.match(v, m.capturedStart() + 1))
        v.replace(m.capturedStart(), m.capturedLength(), QChar(m.captured(2).toUInt(nullptr, m.captured(1).isEmpty() ? 10 : 16)));
    return v.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&");
}

QVariantMap Skins::parseWms(const QString &text)
{
    static const QRegularExpression tag(R"re(<!--.*?-->|<(/?)([A-Za-z][\w:.-]*)((?:[^>"']|"[^"]*"|'[^']*')*)>)re",
                                        QRegularExpression::DotMatchesEverythingOption);
    static const QRegularExpression attr(R"re(([\w:.-]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]*[^\s>/])))re");
    QList<QVariantMap> stack{{{"tag", "#root"}}};
    auto close = [&] {
        const QVariantMap n = stack.takeLast();
        QVariantList kids = stack.last()["children"].toList();
        kids << n;
        stack.last()["children"] = kids;
    };
    for (auto it = tag.globalMatch(text); it.hasNext();) {
        const auto m = it.next();
        if (m.captured(2).isEmpty())
            continue;
        const QString name = m.captured(2).toLower();
        if (!m.captured(1).isEmpty()) {
            for (int i = stack.size() - 1; i > 0; --i) {
                if (stack[i]["tag"] == name) {
                    while (stack.size() > i)
                        close();
                    break;
                }
            }
            continue;
        }
        QVariantList attrs;
        for (auto a = attr.globalMatch(m.captured(3)); a.hasNext();) {
            const auto am = a.next();
            const QString v = am.capturedStart(2) >= 0 ? am.captured(2) : am.capturedStart(3) >= 0 ? am.captured(3) : am.captured(4);
            attrs << QVariant(QVariantList{am.captured(1).toLower(), unescape(v)});
        }
        stack << QVariantMap{{"tag", name}, {"attrs", attrs}};
        if (m.captured(3).trimmed().endsWith('/'))
            close();
    }
    while (stack.size() > 1)
        close();
    return stack.first();
}

static QVariantMap findNode(const QVariantMap &n, const QString &tag)
{
    if (n["tag"] == tag)
        return n;
    for (const QVariant &c : n["children"].toList())
        if (const QVariantMap r = findNode(c.toMap(), tag); !r.isEmpty())
            return r;
    return {};
}

static QString attrOf(const QVariantMap &n, const QString &name)
{
    for (const QVariant &a : n["attrs"].toList())
        if (a.toList().value(0) == name)
            return a.toList().value(1).toString();
    return {};
}

static QString wmsIn(const QString &dir)
{
    const QStringList found = QDir(dir).entryList({"*.wms"}, QDir::Files, QDir::Name);
    return found.isEmpty() ? QString() : dir + "/" + found.first();
}

QVariantList Skins::importWmp(const QString &file, int depth) const
{
    const QFileInfo info(file);
    if (!info.isFile() || depth > 2)
        return {};
    // size and date only, hashing huge zips on every rescan is too slow
    const QString key = info.absoluteFilePath() + QString::number(info.size()) + QString::number(info.lastModified().toSecsSinceEpoch());
    const QString hash = QCryptographicHash::hash(key.toUtf8(), QCryptographicHash::Sha1).toHex().left(10);
    const QString dir = QStandardPaths::writableLocation(QStandardPaths::GenericCacheLocation) + "/orangplayer/wmp/" + info.completeBaseName() + "-" + hash;
    if (!QDir(dir).exists()) {
        // bsdtar reads zip and refuses .. and absolute paths
        const QString tmp = dir + ".part";
        QDir(tmp).removeRecursively();
        QDir().mkpath(tmp);
        QString source = file;
        // some skins factory .wmz files have a broken first entry signature
        if (QFile in(file); in.open(QIODevice::ReadOnly) && !in.peek(4).startsWith("PK") && info.size() < (64 << 20)) {
            QByteArray data = in.readAll();
            if (data.contains("PK\x05\x06")) {
                data.replace(0, 4, "PK\x03\x04");
                QFile fixed(tmp + ".zip");
                if (fixed.open(QIODevice::WriteOnly) && fixed.write(data) == data.size())
                    source = fixed.fileName();
            }
        }
        QProcess::execute("bsdtar", {"-xf", source, "-C", tmp});
        if (source != file)
            QFile::remove(source);
        // skins ignore case and folders in file names, so flatten and lowercase
        QDir().mkpath(dir);
        for (QDirIterator it(tmp, QDir::Files, QDirIterator::Subdirectories); it.hasNext();) {
            const QString p = it.next();
            QFile::rename(p, dir + "/" + QFileInfo(p).fileName().toLower());
        }
        QDir(tmp).removeRecursively();
    }
    const QString wms = wmsIn(dir);
    if (wms.isEmpty()) {
        QVariantList skins;
        for (const QString &inner : QDir(dir).entryList({"*.wmz", "*.zip"}, QDir::Files, QDir::Name))
            skins += importWmp(dir + "/" + inner, depth + 1);
        return skins;
    }
    const QVariantMap root = parseWms(readText(wms)), theme = findNode(root, "theme"), view = findNode(root, "view");
    if (view.isEmpty())
        return {};
    QSize size(attrOf(view, "width").toInt(), attrOf(view, "height").toInt());
    if (size.isEmpty())
        size = QImageReader(dir + "/" + attrOf(view, "backgroundimage").section('\\', -1).toLower()).size();
    QString name = (attrOf(theme, "id").isEmpty() ? info.completeBaseName() : attrOf(theme, "id")).replace('_', ' ').trimmed();
    if (!name.isEmpty())
        name[0] = name[0].toUpper();
    QVariantMap s{{"id", "wmp:" + info.completeBaseName()}, {"name", name}, {"builtin", false},
                  {"author", attrOf(theme, "author")}, {"description", "Windows Media Player skin"},
                  {"dir", dir}, {"source", "qrc:/qt/qml/Orang/WmpSkin.qml"},
                  {"frameless", attrOf(view, "titlebar").toLower() == "false"}, {"transparent", true},
                  {"minWidth", 40}, {"minHeight", 40}};
    if (size.isValid() && !size.isEmpty()) {
        s["width"] = size.width();
        s["height"] = size.height();
    }
    if (QFileInfo::exists(dir + "/preview.png"))
        s["preview"] = QUrl::fromLocalFile(dir + "/preview.png").toString();
    return {s};
}

QString Skins::fixNumbers(const QString &js)
{
    QString out;
    out.reserve(js.size());
    QChar last; // last code character, to tell a regex from a division
    for (int i = 0; i < js.size();) {
        const QChar c = js[i];
        const QChar next = i + 1 < js.size() ? js[i + 1] : QChar();
        int end = i + 1;
        if (c == '/' && next == '/') {
            end = js.indexOf('\n', i);
        } else if (c == '/' && next == '*') {
            end = js.indexOf("*/", i + 2);
            end = end < 0 ? -1 : end + 2;
        } else if (c == '"' || c == '\'' || (c == '/' && (last.isNull() || QStringLiteral("(,=:[!&|?{};+-*%<>~^").contains(last)))) {
            for (; end < js.size() && js[end] != c && js[end] != '\n'; ++end)
                if (js[end] == '\\')
                    ++end;
            ++end;
        } else if (c.isDigit() && (last.isNull() || !(last.isLetterOrNumber() || last == '_' || last == '$' || last == '.'))) {
            while (end < js.size() && (js[end].isLetterOrNumber() || js[end] == '.'))
                ++end;
            const QString num = js.mid(i, end - i);
            static const QRegularExpression legacy("^0[0-9]+$");
            if (legacy.match(num).hasMatch()) {
                bool octal = false;
                const qlonglong v = num.toLongLong(&octal, 8);
                out += QString::number(octal ? v : num.toLongLong());
                last = '0';
                i = end;
                continue;
            }
        }
        if (end < 0 || end > js.size())
            end = js.size();
        out += js.mid(i, end - i);
        if (!c.isSpace() && !(c == '/' && (next == '/' || next == '*')))
            last = js[end - 1];
        i = end;
    }
    return out;
}

QVariantMap Skins::wmpTheme(const QString &dir) const
{
    const QVariantMap theme = findNode(parseWms(readText(wmsIn(dir))), "theme");
    QVariantList views;
    for (const QVariant &v : theme["children"].toList()) {
        const QVariantMap view = v.toMap();
        if (view["tag"] != "view")
            continue;
        QStringList script;
        for (const QString &part : attrOf(view, "scriptfile").split(';', Qt::SkipEmptyParts))
            if (!part.trimmed().startsWith("res://", Qt::CaseInsensitive))
                script << fixNumbers(readText(dir + "/" + part.trimmed().section('\\', -1).toLower()));
        views << QVariantMap{{"id", attrOf(view, "id")}, {"node", view}, {"script", script.join("\n;\n")}};
    }
    return {{"dir", dir}, {"views", views}, {"files", QDir(dir).entryList(QDir::Files)}};
}

int Skins::wmpPixel(const QString &path, int x, int y)
{
    auto it = m_maps.find(path);
    if (it == m_maps.end())
        it = m_maps.insert(path, QImage(path));
    return it->valid(x, y) ? int(it->pixel(x, y) & 0xffffff) : -1;
}

QImage WmpImages::requestImage(const QString &id, QSize *size, const QSize &)
{
    const QUrlQuery q(id.section('?', 1));
    QImage img = QImage(q.queryItemValue("f", QUrl::FullyDecoded)).convertToFormat(QImage::Format_ARGB32);
    QList<QRgb> keys;
    for (const QString &k : q.queryItemValue("k").split(',', Qt::SkipEmptyParts))
        keys << (k.toUInt(nullptr, 16) & 0xffffff);
    const QImage map = q.hasQueryItem("m") ? QImage(q.queryItemValue("m", QUrl::FullyDecoded)) : QImage();
    const QRgb color = q.queryItemValue("c").toUInt(nullptr, 16) & 0xffffff;
    // lossy editing leaves pixels a step off the key colour, allow some slack
    auto keyed = [&](QRgb p) {
        return std::any_of(keys.begin(), keys.end(), [p](QRgb k) {
            return std::abs(qRed(p) - qRed(k)) <= 3 && std::abs(qGreen(p) - qGreen(k)) <= 3 && std::abs(qBlue(p) - qBlue(k)) <= 3;
        });
    };
    if (q.hasQueryItem("s"))
        keys = {q.queryItemValue("s").toUInt(nullptr, 16) & 0xffffff};
    for (int y = 0; y < img.height(); ++y) {
        auto *line = reinterpret_cast<QRgb *>(img.scanLine(y));
        for (int x = 0; x < img.width(); ++x)
            if (q.hasQueryItem("s"))
                line[x] = keyed(line[x]) ? 0 : 0xffffffff;
            else if (keyed(line[x]) || (!map.isNull() && (!map.valid(x, y) || (map.pixel(x, y) & 0xffffff) != color)))
                line[x] = 0;
    }
    if (size)
        *size = img.size();
    return img;
}
