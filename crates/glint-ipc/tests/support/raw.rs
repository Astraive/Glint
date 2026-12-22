//! Raw frames to a server, and the error it parts with.

use glint_ipc::codec::{
    MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES, decode_server_frame, encode_frame, read_frame,
    write_frame,
};
use glint_ipc::{
    ClientFrame, Hello, IpcError, Outcome, RawConnection, SUPPORTED_VERSIONS, ServerFrame,
};

pub fn send(raw: &mut RawConnection, frame: &ClientFrame) {
    write_frame(raw, &encode_frame(frame, MAX_REQUEST_BYTES).unwrap()).unwrap();
}

pub fn send_hello(raw: &mut RawConnection) {
    let hello = Hello::new(SUPPORTED_VERSIONS, "raw-test");
    send(raw, &ClientFrame::Hello(hello));
}

/// Read the error about the connection itself that the server parts with.
pub fn parting_error(raw: &mut RawConnection) -> IpcError {
    let body = read_frame(raw, MAX_RESPONSE_BYTES).unwrap().unwrap();
    let error = match decode_server_frame(&body).unwrap() {
        ServerFrame::Response(response) if response.request_id.is_none() => match response.result {
            Outcome::Error(error) => error,
            Outcome::Ok(body) => panic!("expected an error, got {body:?}"),
        },
        other => panic!("expected an error about the connection, got {other:?}"),
    };
    // Then it closes, which may surface as an error.
    assert!(matches!(
        read_frame(raw, MAX_RESPONSE_BYTES),
        Ok(None) | Err(_)
    ));
    error
}
