#pragma once
#include <QLocalSocket>
#include <QObject>
#include <QQmlEngine>
#include <QTimer>

class Discord : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(bool enabled READ enabled WRITE setEnabled NOTIFY settingsChanged)
    Q_PROPERTY(bool connected READ connected NOTIFY connectedChanged)

public:
    explicit Discord(QObject *parent);
    static Discord *create(QQmlEngine *, QJSEngine *);

    bool enabled() const { return m_enabled; }
    void setEnabled(bool on);
    bool connected() const { return m_ready; }

signals:
    void settingsChanged();
    void connectedChanged();

private:
    void connectToDiscord();
    void disconnectFromDiscord();
    void send(int op, const QJsonObject &body);
    void read();
    void update();

    QLocalSocket *m_socket;
    QTimer m_retry, m_debounce;
    QByteArray m_buffer;
    QString m_path;
    quint64 m_ino = 0;
    bool m_enabled = false, m_ready = false;
};
