(() => {
  // Other people's video or shared screen: live, on the page, and not this Mac's own camera (only a real device has a group id).
  const theirs = (video) => video.srcObject instanceof MediaStream && video.readyState >= 2 && video.clientWidth * video.clientHeight > 0
    && video.srcObject.getVideoTracks().some((t) => t.readyState === "live" && !t.getSettings().groupId);
  post("result", JSON.stringify({ people: [...document.querySelectorAll("video")].filter(theirs).length }));
})();
