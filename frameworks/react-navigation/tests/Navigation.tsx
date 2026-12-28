export function commonScreens(Stack: typeof Flat) {
  return (
    <>
      <Stack.Screen
        name="NotFound"
        getComponent={() => NotFoundScreen}
        options={{title: 'Not Found'}}
      />
      <Stack.Screen name="Profile" component={ProfileScreen} />
      <Tab.Screen name="Home">{() => <HomeScreen />}</Tab.Screen>
      <Other name="NotAScreen" />
    </>
  )
}
