// Sparkle EdDSA checks that do not depend on Sparkle's own tools.
//   swift ed25519.swift public-key          < base64 seed   → base64 public key
//   swift ed25519.swift verify <pub> <file> <signature>     → exit 0 when valid
import CryptoKit
import Foundation

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("ed25519: \(message)\n".utf8))
    exit(1)
}

let args = CommandLine.arguments.dropFirst()
switch args.first {
case "public-key":
    let input = String(decoding: FileHandle.standardInput.readDataToEndOfFile(), as: UTF8.self)
    guard let seed = Data(base64Encoded: input.trimmingCharacters(in: .whitespacesAndNewlines)),
          let key = try? Curve25519.Signing.PrivateKey(rawRepresentation: seed)
    else { fail("stdin is not a base64 32-byte seed") }
    print(key.publicKey.rawRepresentation.base64EncodedString())
case "verify" where args.count == 4:
    let rest = Array(args.dropFirst())
    guard let pub = Data(base64Encoded: rest[0]),
          let key = try? Curve25519.Signing.PublicKey(rawRepresentation: pub),
          let signature = Data(base64Encoded: rest[2]),
          let data = FileManager.default.contents(atPath: rest[1])
    else { fail("bad public key, file or signature") }
    guard key.isValidSignature(signature, for: data) else { fail("signature does not match \(rest[1])") }
    print("ok: \(rest[1])")
default:
    fail("usage: public-key < seed | verify <public-key> <file> <signature>")
}
