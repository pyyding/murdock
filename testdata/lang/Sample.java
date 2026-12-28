package com.acme.books;

import com.acme.time.Clock;
import java.util.List;

/** Loads books. */
@Service
public class BookService implements Loader {
  private final Clock clock;
  static final int MAX = 3;

  public BookService(Clock clock) { this.clock = clock; }

  @Override
  public List<String> names(int n) {
    if (n >= MAX) { return List.of(); }
    return this.clock.ids(n);
  }

  record Pair(String a, int b) {}

  enum Level { LOW, HIGH }

  interface Hook { void run(); }

  @interface Marker {}
}
