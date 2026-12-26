import AppKit
import CryptoKit

let files = FileManager.default
let applications = files.homeDirectoryForCurrentUser.appendingPathComponent("Applications")
let app = applications.appendingPathComponent("Zee.app")
let marker = applications.appendingPathComponent(".zee-managed")
let fingerprint = applications.appendingPathComponent(".zee-managed.sha256")
let receipt = Data("zee-v1\n".utf8)

struct InstallError: LocalizedError {
    let errorDescription: String?
    init(_ message: String) { errorDescription = message }
}

func type(_ url: URL) throws -> FileAttributeType? {
    do {
        return try files.attributesOfItem(atPath: url.path)[.type] as? FileAttributeType
    } catch CocoaError.fileReadNoSuchFile {
        return nil
    }
}

// Include even hidden files and empty directories not sealed by codesign.
func verifiedDigest(_ bundle: URL) throws -> Data {
    var records: [(path: Data, kind: UInt8, digest: Data)] = []
    func visit(_ folder: URL, _ prefix: String) throws {
        for name in try files.contentsOfDirectory(atPath: folder.path) {
            let child = folder.appendingPathComponent(name)
            let path = prefix + name
            switch try type(child) {
            case .typeDirectory:
                records.append((Data(path.utf8), 0x44, Data()))
                try visit(child, path + "/")
            case .typeRegular:
                let bytes = try Data(contentsOf: child, options: .mappedIfSafe)
                records.append((Data(path.utf8), 0x46, Data(SHA256.hash(data: bytes))))
            default:
                throw InstallError("Unexpected file or link inside Zee.app.")
            }
        }
    }
    try visit(bundle, "")
    let verify = Process()
    verify.executableURL = URL(fileURLWithPath: "/usr/bin/codesign")
    verify.arguments = ["--verify", "--deep", "--strict", bundle.path]
    try verify.run()
    verify.waitUntilExit()
    guard verify.terminationStatus == 0, Bundle(url: bundle)?.bundleIdentifier == "xyz.skspace.zee",
          files.isExecutableFile(atPath: bundle.appendingPathComponent("Contents/MacOS/Zee").path) else {
        throw InstallError("Zee failed verification. Download a fresh installer.")
    }

    var hash = SHA256()
    for record in records.sorted(by: { $0.path.lexicographicallyPrecedes($1.path) }) {
        hash.update(data: Data([record.kind]) + record.path + Data([0]) + record.digest)
    }
    let hex = hash.finalize().map { String(format: "%02x", $0) }.joined()
    return Data((hex + "\n").utf8)
}

func readDigest() throws -> Data {
    var info = stat()
    guard lstat(fingerprint.path, &info) == 0, info.st_mode & S_IFMT == S_IFREG,
          info.st_size == 65, info.st_uid == getuid(), info.st_mode & 0o022 == 0 else {
        throw InstallError("Missing or unsafe Zee ownership receipt.")
    }
    return try Data(contentsOf: fingerprint)
}

func matches(_ url: URL, _ digest: Data) -> Bool {
    (try? type(url)) == .typeDirectory && (try? verifiedDigest(url)) == digest
}

func install() throws {
    guard getuid() != 0 else { throw InstallError("Install as your own user, not root.") }
    if try type(applications) == nil {
        try files.createDirectory(at: applications, withIntermediateDirectories: false)
    }
    guard try type(applications) == .typeDirectory else {
        throw InstallError("~/Applications must be a real folder, not a link.")
    }
    let existing = try type(app)
    if existing == nil, try type(fingerprint) != nil {
        throw InstallError("Remove the stale .zee-managed.sha256 receipt before installing.")
    }
    let markerType = try type(marker)
    if markerType != nil {
        guard markerType == .typeRegular, try Data(contentsOf: marker) == receipt else {
            throw InstallError("Unexpected installation receipt in ~/Applications.")
        }
    }
    if existing != nil {
        guard existing == .typeDirectory, markerType != nil else {
            throw InstallError("Move the existing ~/Applications/Zee.app aside before installing.")
        }
        guard NSRunningApplication.runningApplications(withBundleIdentifier: "xyz.skspace.zee").isEmpty else {
            throw InstallError("Quit Zee before upgrading.")
        }
    }

    let temp = applications.appendingPathComponent(".zee-\(UUID().uuidString)")
    try files.createDirectory(at: temp, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
    var cleanup = true
    defer { if cleanup { try? files.removeItem(at: temp) } }
    let staged = temp.appendingPathComponent("Zee.app")
    try files.copyItem(at: Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/Zee.app"), to: staged)
    let next = try verifiedDigest(staged)
    if markerType == nil { try receipt.write(to: marker, options: .withoutOverwriting) }
    let lock = open(marker.path, O_RDONLY | O_NOFOLLOW)
    guard lock >= 0 else { throw InstallError("Cannot open installation receipt.") }
    defer { close(lock) }
    guard flock(lock, LOCK_EX | LOCK_NB) == 0 else {
        throw InstallError("Another Zee update is running.")
    }
    guard try type(applications.appendingPathComponent(".zee-managed.pending")) == nil else {
        throw InstallError("Open Zee to finish the pending update before installing.")
    }
    var previous: Data?
    if existing != nil {
        previous = try readDigest()
        guard try verifiedDigest(app) == previous else {
            throw InstallError("Zee.app has changed. Move it aside before installing.")
        }
    }
    let flags = existing == nil ? RENAME_EXCL : RENAME_SWAP
    do {
        guard renamex_np(staged.path, app.path, UInt32(flags)) == 0 else {
            throw NSError(domain: NSPOSIXErrorDomain, code: Int(errno))
        }
        cleanup = false
        do {
            #if INSTALLER_RACE_TEST
            if CommandLine.arguments.contains("--replace-live") {
                try files.moveItem(at: app, to: temp.appendingPathComponent("Candidate.app"))
                try files.createDirectory(at: app, withIntermediateDirectories: false)
                try Data("foreign".utf8).write(to: app.appendingPathComponent("personal"))
                throw InstallError("Simulated receipt write failure")
            }
            try Data("foreign".utf8).write(to: fingerprint, options: .atomic)
            #endif
            guard matches(app, next) else { throw InstallError("Installed Zee.app changed.") }
            // Recheck the displaced bundle before allowing cleanup to remove it.
            if let previous {
                guard matches(staged, previous), try readDigest() == previous else {
                    throw InstallError("Zee.app changed while installing.")
                }
            }
            try next.write(to: fingerprint, options: existing == nil ? .withoutOverwriting : .atomic)
            cleanup = true
        } catch {
            // Never move a foreign app into automatic cleanup, even if it
            // arrived between the preflight check and the rollback rename.
            guard matches(app, next),
                  renamex_np(app.path, staged.path, UInt32(flags)) == 0,
                  matches(staged, next) else {
                throw InstallError("Cannot undo installation. Recovery folder: \(temp.path)")
            }
            cleanup = true
            throw error
        }
    } catch {
        if cleanup && markerType == nil { try? files.removeItem(at: marker) }
        throw error
    }
}

func prompt(_ title: String, _ message: String, _ action: String) -> Bool {
    let alert = NSAlert()
    alert.messageText = title
    alert.informativeText = message
    alert.addButton(withTitle: action)
    alert.addButton(withTitle: "Cancel")
    return alert.runModal() == .alertFirstButtonReturn
}

let interactive = !CommandLine.arguments.contains("--install")
if interactive {
    NSApplication.shared.setActivationPolicy(.regular)
    NSApplication.shared.activate(ignoringOtherApps: true)
    if !prompt("Install Zee?", "Install or replace Zee in your Applications folder (~/Applications). Your projects and settings stay in place.", "Install") {
        exit(0)
    }
}
do {
    try install()
    if interactive && prompt("Zee installed", app.path, "Open Zee") {
        if !NSWorkspace.shared.open(app) { throw InstallError("Open Zee from ~/Applications.") }
    }
} catch {
    if interactive { NSAlert(error: error).runModal() }
    FileHandle.standardError.write(Data((error.localizedDescription + "\n").utf8))
    exit(1)
}
