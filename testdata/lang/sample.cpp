#include <string>

// An invoice.
class Invoice {
public:
    explicit Invoice(std::string id) : id_(std::move(id)) {}
    bool paid() const { return total_ == 0; }

private:
    std::string id_;
    int total_ = 42;
};
