using System;
using System.Collections.Generic;

namespace Acme.Books
{
    /// <summary>Loads books.</summary>
    [Serializable]
    public class BookService : ILoader
    {
        private readonly IClock _clock;
        public const int Max = 3;

        public BookService(IClock clock) => _clock = clock;

        public IList<string> Names(int n)
        {
            var list = new List<string>();
            for (var i = 0; i < n && i < Max; i++) { list.Add($"book {i}"); }
            return list;
        }
    }

    public record Pair(string A, int B);
    public enum Level { Low, High }
}
