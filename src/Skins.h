#pragma once
#include <QHash>
#include <QImage>
#include <QObject>
#include <QQmlEngine>
#include <QQuickImageProvider>
#include <QVariant>
#include <QWindow>

class QFileSystemWatcher;

class Skins : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(QVariantList skins READ skins NOTIFY skinsChanged)
    Q_PROPERTY(QString userDir READ userDir CONSTANT)

public:
    explicit Skins(QObject *parent);
    static Skins *create(QQmlEngine *, QJSEngine *);

    QVariantList skins() const { return m_skins; }
    QString userDir() const;
    Q_INVOKABLE QVariantMap skin(const QString &id) const;
    Q_INVOKABLE bool trusted(const QString &id) const;
    Q_INVOKABLE void trust(const QString &id);
    Q_INVOKABLE void rescan();
    // kwin keeps the frame and opaqueness of a reshown window, so make a new one
    Q_INVOKABLE void remakeWindow(QWindow *window);

    Q_INVOKABLE QVariantMap wmpTheme(const QString &dir) const;
    Q_INVOKABLE int wmpPixel(const QString &path, int x, int y);
    // lenient, wmp skins have missing spaces and repeated attributes
    static QVariantMap parseWms(const QString &text);
    static QString readText(const QString &path);
    // jscript takes 00 and 010 as numbers, the qt engine refuses them
    static QString fixNumbers(const QString &js);

signals:
    void skinsChanged();

private:
    static QString fingerprint(const QString &dir);
    QVariantList importWmp(const QString &file, int depth = 0) const;
    QHash<QString, QImage> m_maps;
    QVariantList m_skins;
    QFileSystemWatcher *m_watcher;
};

// image://wmp/i?f=<file>&k=<colours>&m=<map>&c=<colour> or &s=<clip colour>
class WmpImages : public QQuickImageProvider
{
public:
    WmpImages() : QQuickImageProvider(QQuickImageProvider::Image) {}
    QImage requestImage(const QString &id, QSize *size, const QSize &) override;
};
