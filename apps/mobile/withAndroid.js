const { AndroidConfig, withAndroidManifest } = require('expo/config-plugins');

module.exports = config => withAndroidManifest(config, config => {
  const manifest = config.modResults;
  AndroidConfig.Manifest.getMainApplicationOrThrow(manifest).$['android:usesCleartextTraffic'] = 'true';
  return config;
});
