#pragma once
#include <QLocalServer>
#include <QLocalSocket>
#include <cstring>

// The desktop adapter implements the same two invokables and native-endian
// packet header as AppLoad. QLocalSocket is a stream, not Linux SEQPACKET.
class Endpoint : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString applicationID MEMBER applicationID)
    QString applicationID;
    QLocalSocket *peer = nullptr;
    QByteArray buffer;
    struct Header {
        qint32 kind;
        qint32 length;
    };

  public:
    QLocalServer server;
    Endpoint() {
        connect(&server, &QLocalServer::newConnection, this, [this] {
            peer = server.nextPendingConnection();
            server.close();
            connect(peer, &QLocalSocket::readyRead, this, [this] {
                buffer += peer->readAll();
                while (buffer.size() >= qsizetype(sizeof(Header))) {
                    Header h;
                    std::memcpy(&h, buffer.constData(), sizeof h);
                    if (h.length < 0 || h.length > 10485760)
                        qFatal("Invalid AppLoad payload");
                    const auto end = qsizetype(sizeof h) + h.length;
                    if (buffer.size() < end)
                        break;
                    const auto text = QString::fromUtf8(buffer.constData() + sizeof h, h.length);
                    buffer.remove(0, end);
                    emit messageReceived(h.kind, text);
                }
            });
            sendMessage(-2, "1");
        });
    }
    Q_INVOKABLE void sendMessage(int kind, const QString &message) {
        if (!peer)
            return;
        const auto bytes = message.toUtf8();
        Header header{kind, qint32(bytes.size())};
        peer->write(reinterpret_cast<const char *>(&header), sizeof header);
        peer->write(bytes);
    }
    Q_INVOKABLE void terminate() {
        if (peer) {
            sendMessage(-1, "close");
            peer->flush();
            peer->disconnectFromServer();
        }
        server.close();
    }
  signals:
    void messageReceived(int type, QString contents);
};
