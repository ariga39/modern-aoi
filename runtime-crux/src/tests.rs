use super::*;

fn action(target: &str) -> SemanticAction {
    SemanticAction {
        target: target.into(),
        ..Default::default()
    }
}
fn open(path: &Path) -> Result<Session> {
    Session::new(
        Box::new(orbit::TestScriptTitle::default()),
        Profile::open(path)?,
        Default::default(),
        Default::default(),
    )
}

#[test]
fn rejected_reply_rearms_movie_and_does_not_advance() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut session = open(dir.path())?;
    let before = session.dispatch(action("films")).view;
    let id = session.movie_request_id().unwrap();
    let mut reply = action("movie:skip");
    reply.value = id.into();
    reply.expected_rev = Some(before.screen_rev - 1);
    let rejected = session.dispatch(reply.clone());
    assert!(!rejected.diag.accepted && rejected.audio.is_empty());
    assert_eq!(rejected.view.screen_rev, before.screen_rev);
    assert_eq!(session.movie_request_id(), Some(id));
    reply.expected_rev = Some(before.screen_rev);
    assert!(session.dispatch(reply).diag.accepted);
    assert_ne!(session.movie_request_id(), Some(id));
    Ok(())
}
