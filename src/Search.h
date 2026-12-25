#pragma once
#include <QObject>
#include <QPointer>
#include <QProcess>
#include <QQmlEngine>
#include <QVariant>
#include <functional>

class QNetworkAccessManager;

class Search : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(QString query READ query NOTIFY resultsChanged)
    Q_PROPERTY(QVariantMap results READ results NOTIFY resultsChanged)
    Q_PROPERTY(QStringList pending READ pending NOTIFY resultsChanged)
    Q_PROPERTY(QVariantMap errors READ errors NOTIFY resultsChanged)

public:
    explicit Search(QObject *parent);
    static Search *create(QQmlEngine *, QJSEngine *);
    static Search *instance() { return s_instance; }

    QString query() const { return m_query; }
    QVariantMap results() const { return m_results; }
    QStringList pending() const { return m_pending; }
    QVariantMap errors() const { return m_errors; }

    Q_INVOKABLE void run(const QString &query, const QStringList &sources = {});
    Q_INVOKABLE void resolveLink(const QString &url);
    Q_INVOKABLE void inspect(const QString &url);
    void provide(const QString &query, const QString &source, const QVariantList &tracks, const QString &error = {});
    void match(const QVariantMap &track, QObject *context, const std::function<void(const QString &)> &done);
    void radio(const QVariantMap &seed, const QVariantList &exclude, const std::function<void(const QVariantList &)> &done);

signals:
    void resultsChanged();
    void linkResolved(const QString &url, const QString &title, const QVariantList &tracks);
    void linkFailed(const QString &url, const QString &error);
    void inspected(const QString &url, const QVariantMap &track);
    void spotifyWanted(const QString &query);

private:
    void ytdlp(const QString &source, const QStringList &args);
    void ytmusic();
    void ytmusicSongs(const QString &query, const std::function<void(const QVariantList &, const QString &)> &done);

    static Search *s_instance;
    QNetworkAccessManager *m_net;
    QString m_query;
    QVariantMap m_results, m_errors;
    QStringList m_pending;
    QList<QPointer<QProcess>> m_procs;
    QPointer<QProcess> m_inspect;
};
