import Foundation
import Network

let listener = try! NWListener(using: .tcp, on: 8731)
listener.newConnectionHandler = { connection in
    connection.start(queue: .global())
    // Minimal HTTP handling is intentionally small; production companion expands this.
}
listener.start(queue: .global())
print("iVM Companion listening on port 8731")
RunLoop.main.run()
